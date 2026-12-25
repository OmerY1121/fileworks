//! Shared, read-only boundary for desktop and CLI. No execution or approval API.
use super::*;
use crate::core::storage::ScanCancellation;
use serde::{Deserialize, Serialize};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

pub const MAX_REQUEST_BYTES: usize = 256 * 1024;
const MAX_RESPONSE_BYTES: usize = 32 * 1024 * 1024;

#[derive(Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum CompareRequest {
    File {
        left: PathBuf,
        right: PathBuf,
        #[serde(default)]
        metadata: bool,
    },
    Binary {
        left: PathBuf,
        right: PathBuf,
    },
    Folder {
        left: PathBuf,
        right: PathBuf,
        #[serde(default)]
        metadata: bool,
    },
    Rename {
        left: PathBuf,
        right: PathBuf,
    },
    Text {
        left: PathBuf,
        right: PathBuf,
        #[serde(default)]
        whitespace: TextWhitespace,
        #[serde(default)]
        ignore_line_endings: bool,
        #[serde(default)]
        detail: TextDetail,
    },
    Json {
        left: PathBuf,
        right: PathBuf,
    },
    Csv {
        left: PathBuf,
        right: PathBuf,
        #[serde(default)]
        key_columns: Vec<String>,
    },
    Image {
        left: PathBuf,
        right: PathBuf,
        #[serde(default)]
        difference_map: bool,
    },
}

impl CompareRequest {
    pub fn parse(input: &str) -> Result<Self, String> {
        if input.len() > MAX_REQUEST_BYTES {
            return Err("Comparison request too large".into());
        }
        serde_json::from_str(input).map_err(|_| "Invalid comparison request".into())
    }
    pub fn paths(&self) -> [&Path; 2] {
        let (left, right) = match self {
            Self::File { left, right, .. }
            | Self::Binary { left, right }
            | Self::Folder { left, right, .. }
            | Self::Rename { left, right }
            | Self::Text { left, right, .. }
            | Self::Json { left, right }
            | Self::Csv { left, right, .. }
            | Self::Image { left, right, .. } => (left, right),
        };
        [left.as_path(), right.as_path()]
    }
    pub fn validate(&self) -> Result<(), String> {
        for path in self.paths() {
            super::snapshot::validate_path(path).map_err(|e| e.to_string())?;
        }
        if let Self::Csv { key_columns, .. } = self
            && (key_columns.len() > 256
                || key_columns.iter().any(|k| k.len() > 4096 || k.is_empty())
                || key_columns
                    .iter()
                    .collect::<std::collections::HashSet<_>>()
                    .len()
                    != key_columns.len())
        {
            return Err("Invalid CSV key columns".into());
        }
        Ok(())
    }
}

// Bound serialized output without building an intermediate serde_json::Value tree.
struct BoundedOutput(Vec<u8>);
impl Write for BoundedOutput {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if bytes.len() > MAX_RESPONSE_BYTES - self.0.len() {
            return Err(io::Error::other("Comparison response limit exceeded"));
        }
        self.0.extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[derive(Serialize)]
struct Envelope<'a, T> {
    kind: &'static str,
    result: &'a T,
    progress: CompareProgress,
}
fn encode<T: Serialize>(
    kind: &'static str,
    result: &T,
    ctx: &CompareContext,
) -> Result<String, String> {
    ctx.check_cancelled().map_err(|e| e.to_string())?;
    let mut output = BoundedOutput(Vec::new());
    serde_json::to_writer(
        &mut output,
        &Envelope {
            kind,
            result,
            progress: ctx.progress(),
        },
    )
    .map_err(|e| e.to_string())?;
    ctx.check_cancelled().map_err(|e| e.to_string())?;
    String::from_utf8(output.0).map_err(|e| e.to_string())
}

// image crate enums do not implement Serialize; preserve their names at the boundary.
#[derive(Serialize)]
struct ImageMetadataView<'a> {
    width: u32,
    height: u32,
    format: String,
    color: String,
    file_bytes: u64,
    modified: &'a std::time::SystemTime,
    created: &'a Option<std::time::SystemTime>,
}
impl<'a> From<&'a ImageMetadata> for ImageMetadataView<'a> {
    fn from(m: &'a ImageMetadata) -> Self {
        Self {
            width: m.width,
            height: m.height,
            format: format!("{:?}", m.format),
            color: format!("{:?}", m.color),
            file_bytes: m.file_bytes,
            modified: &m.modified,
            created: &m.created,
        }
    }
}
#[derive(Serialize)]
struct ImageView<'a> {
    left: ImageMetadataView<'a>,
    right: ImageMetadataView<'a>,
    metadata_changes: &'a ImageMetadataChanges,
    pixels: &'a Option<PixelDifference>,
}

pub fn run_comparison(
    request: CompareRequest,
    cancellation: ScanCancellation,
) -> Result<String, String> {
    request.validate()?;
    let mode = match &request {
        CompareRequest::File { metadata: true, .. }
        | CompareRequest::Folder { metadata: true, .. } => CompareMode::Metadata,
        _ => CompareMode::Content,
    };
    let mut ctx = CompareContext::new(
        CompareOptions {
            mode,
            limits: CompareLimits::default(),
        },
        cancellation,
    );
    ctx.check_cancelled().map_err(|e| e.to_string())?;
    macro_rules! result {
        ($kind:literal, $call:expr) => {{
            let value = $call.map_err(|e| e.to_string())?;
            encode($kind, &value, &ctx)
        }};
    }
    match request {
        CompareRequest::File { left, right, .. } => {
            result!("file", compare_files(left, right, &mut ctx))
        }
        CompareRequest::Binary { left, right } => {
            result!("binary", compare_binary_files(left, right, &mut ctx))
        }
        CompareRequest::Folder { left, right, .. } => {
            result!("folder", compare_folders(left, right, &mut ctx))
        }
        CompareRequest::Rename { left, right } => {
            result!("rename", detect_renames(left, right, &mut ctx))
        }
        CompareRequest::Text {
            left,
            right,
            whitespace,
            ignore_line_endings,
            detail,
        } => result!(
            "text",
            compare_text_files(
                left,
                right,
                TextCompareOptions {
                    whitespace,
                    ignore_line_endings,
                    detail
                },
                &mut ctx
            )
        ),
        CompareRequest::Json { left, right } => {
            result!("json", compare_json_files(left, right, &mut ctx))
        }
        CompareRequest::Csv {
            left,
            right,
            key_columns,
        } => result!(
            "csv",
            compare_csv_files(left, right, &CsvCompareOptions { key_columns }, &mut ctx)
        ),
        CompareRequest::Image {
            left,
            right,
            difference_map,
        } => {
            let value = compare_images(
                left,
                right,
                ImageCompareOptions { difference_map },
                &mut ctx,
            )
            .map_err(|e| e.to_string())?;
            encode(
                "image",
                &ImageView {
                    left: (&value.left).into(),
                    right: (&value.right).into(),
                    metadata_changes: &value.metadata_changes,
                    pixels: &value.pixels,
                },
                &ctx,
            )
        }
    }
}
