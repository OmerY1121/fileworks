use super::detection::{FormatDetection, detect_archive};
use super::gzip_io::{inspect_gzip, verify_gzip};
use super::inspection::{ArchiveReport, IntegrityStatus};
use super::tar_extract::{inspect_tar, verify_tar};
use super::zip_extract::{inspect_zip, verify_zip};
use super::{ArchiveFormat, ArchiveLimits, invalid};

use std::collections::BTreeMap;
use std::io;
use std::path::Path;

const MAX_EXAMPLES: usize = 8;
const HIGH_RATIO: u128 = 100;
const MIN_RATIO_BYTES: u64 = 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum FindingKind {
    FormatMismatch,
    UnknownExtension,
    ExecutableFile,
    ScriptFile,
    DoubleExtension,
    NestedArchive,
    HiddenPath,
    HighCompressionRatio,
    IntegrityNotChecked,
    StructureOnlyIntegrity,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FindingSeverity {
    Information,
    Warning,
}

impl FindingKind {
    pub fn severity(self) -> FindingSeverity {
        match self {
            Self::FormatMismatch
            | Self::ExecutableFile
            | Self::ScriptFile
            | Self::DoubleExtension
            | Self::HighCompressionRatio => FindingSeverity::Warning,

            _ => FindingSeverity::Information,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct XRayFinding {
    pub kind: FindingKind,
    pub severity: FindingSeverity,
    pub count: u64,
    pub examples: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct XRayReport {
    pub detection: FormatDetection,
    pub archive: ArchiveReport,
    pub findings: Vec<XRayFinding>,
}

impl XRayReport {
    pub fn warning_count(&self) -> usize {
        self.findings
            .iter()
            .filter(|finding| finding.severity == FindingSeverity::Warning)
            .count()
    }
}

type Findings = BTreeMap<FindingKind, XRayFinding>;

fn record(findings: &mut Findings, kind: FindingKind, name: Option<&str>) {
    let finding = findings.entry(kind).or_insert_with(|| XRayFinding {
        kind,
        severity: kind.severity(),
        count: 0,
        examples: Vec::new(),
    });

    finding.count = finding.count.saturating_add(1);

    if finding.examples.len() < MAX_EXAMPLES
        && let Some(name) = name
    {
        finding.examples.push(name.to_owned());
    }
}

fn executable(extension: &str) -> bool {
    matches!(
        extension,
        "exe"
            | "com"
            | "scr"
            | "dll"
            | "msi"
            | "msp"
            | "cpl"
            | "sys"
            | "ocx"
            | "appx"
            | "msix"
            | "jar"
            | "apk"
            | "appimage"
            | "so"
            | "dylib"
    )
}

fn script(extension: &str) -> bool {
    matches!(
        extension,
        "bat"
            | "cmd"
            | "ps1"
            | "psm1"
            | "vbs"
            | "vbe"
            | "js"
            | "jse"
            | "wsf"
            | "wsh"
            | "hta"
            | "sh"
            | "bash"
            | "py"
            | "pyw"
            | "reg"
            | "lnk"
            | "url"
            | "desktop"
    )
}

fn document_like(extension: &str) -> bool {
    matches!(
        extension,
        "pdf"
            | "txt"
            | "doc"
            | "docx"
            | "xls"
            | "xlsx"
            | "ppt"
            | "pptx"
            | "jpg"
            | "jpeg"
            | "png"
            | "gif"
            | "mp3"
            | "mp4"
            | "csv"
            | "rtf"
    )
}

fn nested_archive(extension: &str) -> bool {
    matches!(
        extension,
        "zip" | "rar" | "7z" | "tar" | "gz" | "tgz" | "bz2" | "xz" | "zst" | "cab" | "iso"
    )
}

fn high_ratio(expanded: u64, compressed: u64) -> bool {
    expanded >= MIN_RATIO_BYTES
        && compressed > 0
        && u128::from(expanded) >= u128::from(compressed) * HIGH_RATIO
}

fn analyze_report(detection: FormatDetection, archive: ArchiveReport) -> XRayReport {
    let mut findings = Findings::new();

    if detection.mismatch() {
        record(&mut findings, FindingKind::FormatMismatch, None);
    }

    if detection.extension.is_none() {
        record(&mut findings, FindingKind::UnknownExtension, None);
    }

    match archive.integrity {
        IntegrityStatus::NotChecked => {
            record(&mut findings, FindingKind::IntegrityNotChecked, None)
        }

        IntegrityStatus::StructureOnly => {
            record(&mut findings, FindingKind::StructureOnlyIntegrity, None)
        }

        IntegrityStatus::ChecksumVerified => {}
    }

    for entry in &archive.entries {
        let name = entry.name.as_str();

        if name
            .split('/')
            .any(|part| part.starts_with('.') && part.len() > 1)
        {
            record(&mut findings, FindingKind::HiddenPath, Some(name));
        }

        if entry.directory {
            continue;
        }

        if entry
            .compressed_bytes
            .is_some_and(|compressed| high_ratio(entry.original_bytes, compressed))
        {
            record(&mut findings, FindingKind::HighCompressionRatio, Some(name));
        }

        let filename = name.rsplit('/').next().unwrap_or(name).to_ascii_lowercase();

        let Some((stem, extension)) = filename.rsplit_once('.') else {
            continue;
        };

        let is_executable = executable(extension);
        let is_script = script(extension);

        if is_executable {
            record(&mut findings, FindingKind::ExecutableFile, Some(name));
        }

        if is_script {
            record(&mut findings, FindingKind::ScriptFile, Some(name));
        }

        if (is_executable || is_script)
            && stem
                .rsplit_once('.')
                .is_some_and(|(_, previous)| document_like(previous))
        {
            record(&mut findings, FindingKind::DoubleExtension, Some(name));
        }

        if nested_archive(extension) {
            record(&mut findings, FindingKind::NestedArchive, Some(name));
        }
    }

    if matches!(archive.format, ArchiveFormat::TarGz | ArchiveFormat::Gzip)
        && high_ratio(archive.total_bytes, archive.archive_bytes)
    {
        record(&mut findings, FindingKind::HighCompressionRatio, None);
    }

    XRayReport {
        detection,
        archive,
        findings: findings.into_values().collect(),
    }
}

pub fn analyze_archive(
    source: &Path,
    limits: ArchiveLimits,
    verify_content: bool,
) -> io::Result<XRayReport> {
    let detection = detect_archive(source)?;

    let format = detection
        .content
        .ok_or_else(|| invalid("Unrecognized archive format"))?;

    let archive = match (format, verify_content) {
        (ArchiveFormat::Zip, false) => inspect_zip(source, limits)?,

        (ArchiveFormat::Zip, true) => verify_zip(source, limits)?,

        (ArchiveFormat::Tar | ArchiveFormat::TarGz, false) => inspect_tar(source, format, limits)?,

        (ArchiveFormat::Tar | ArchiveFormat::TarGz, true) => verify_tar(source, format, limits)?,

        (ArchiveFormat::Gzip, false) => inspect_gzip(source, limits)?,

        (ArchiveFormat::Gzip, true) => verify_gzip(source, limits)?,
    };

    Ok(analyze_report(detection, archive))
}

#[cfg(test)]
mod tests;
