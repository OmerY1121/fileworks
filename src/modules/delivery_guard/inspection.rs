use serde::Serialize;
use serde_json::Value;
use std::collections::HashSet;
use std::fs::Metadata;
use std::io::{Read, Seek};
use std::path::Path;
use std::sync::atomic::AtomicBool;

pub(super) const INSPECTION_BYTES: usize = 256 * 1024;
const MAX_REFERENCES: usize = 256;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FindingKind {
    HiddenPath,
    TemporaryFile,
    SensitiveFilename,
    PrivateKeyMarker,
    CredentialAssignment,
    MissingDependency,
    ExternalDependency,
    UnresolvedDependency,
    DocumentMetadata,
    EmbeddedContent,
    UninspectedContainer,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ContentCoverage {
    CompleteUtf8,
    Utf8Prefix,
    NonUtf8OrBinary,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DependencyCoverage {
    UnsupportedFormat,
    Inspected,
    Unresolved,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Finding {
    pub kind: FindingKind,
    /// A parsed local dependency path, when available. Raw values are never included.
    pub dependency: Option<String>,
}

pub(super) fn inspect_names(source: &str, output: &str, metadata: &Metadata) -> Vec<Finding> {
    let mut findings = Vec::new();
    if [source, output]
        .into_iter()
        .any(|path| path.split('/').any(|part| part.starts_with('.')))
        || windows_hidden(metadata)
    {
        add(&mut findings, FindingKind::HiddenPath, None);
    }

    for path in [source, output] {
        let name = path.rsplit('/').next().unwrap_or(path).to_ascii_lowercase();
        if [".tmp", ".bak", ".swp", "~"]
            .iter()
            .any(|suffix| name.ends_with(suffix))
            || name.starts_with("~$")
        {
            add(&mut findings, FindingKind::TemporaryFile, None);
        }
        if name == ".env"
            || name.starts_with(".env.")
            || [".pem", ".key", ".pfx", ".p12"]
                .iter()
                .any(|suffix| name.ends_with(suffix))
            || matches!(name.as_str(), "id_rsa" | "id_ed25519" | "credentials.json")
        {
            add(&mut findings, FindingKind::SensitiveFilename, None);
        }
    }
    findings
}

fn windows_hidden(metadata: &Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        metadata.file_attributes() & 0x2 != 0
    }
    #[cfg(not(windows))]
    {
        let _ = metadata;
        false
    }
}

pub(super) fn inspect_content(
    prefix: &[u8],
    complete: bool,
    findings: &mut Vec<Finding>,
) -> ContentCoverage {
    let text = match std::str::from_utf8(prefix) {
        Ok(text) => text,
        Err(error) if !complete && error.error_len().is_none() => {
            std::str::from_utf8(&prefix[..error.valid_up_to()]).unwrap_or_default()
        }
        Err(_) => return ContentCoverage::NonUtf8OrBinary,
    };
    if text.contains('\0') {
        return ContentCoverage::NonUtf8OrBinary;
    }
    for line in text.lines() {
        if line.contains("-----BEGIN ") && line.contains("PRIVATE KEY-----") {
            add(findings, FindingKind::PrivateKeyMarker, None);
        }
        if let Some((key, value)) = line.split_once('=')
            && !value.trim().is_empty()
            && matches!(
                key.trim()
                    .trim_start_matches("export ")
                    .to_ascii_uppercase()
                    .as_str(),
                "API_KEY" | "SECRET_KEY" | "ACCESS_TOKEN" | "PRIVATE_KEY" | "PASSWORD"
            )
        {
            add(findings, FindingKind::CredentialAssignment, None);
        }
    }
    if complete {
        ContentCoverage::CompleteUtf8
    } else {
        ContentCoverage::Utf8Prefix
    }
}

/// Metadata markers are advisory. Container entries are inspected in place
/// under the shared ZIP metadata bounds, with no extraction or network access.
pub(super) fn inspect_metadata(
    source: &str,
    prefix: &[u8],
    file: &mut (impl Read + Seek),
    cancel: &AtomicBool,
    findings: &mut Vec<Finding>,
) {
    fn contains(bytes: &[u8], marker: &[u8]) -> bool {
        bytes.windows(marker.len()).any(|window| window == marker)
    }

    if (prefix.starts_with(b"%PDF-")
        && [b"/Author".as_slice(), b"/Creator", b"/Metadata"]
            .iter()
            .any(|name| contains(prefix, name)))
        || (prefix.starts_with(b"\xff\xd8") && contains(prefix, b"Exif\0\0"))
    {
        add(findings, FindingKind::DocumentMetadata, None);
    }
    if prefix.starts_with(b"%PDF-") && contains(prefix, b"/EmbeddedFile") {
        add(findings, FindingKind::EmbeddedContent, None);
    }

    let extension = Path::new(source)
        .extension()
        .and_then(|ext| ext.to_str())
        .unwrap_or_default();
    if !matches!(
        extension.to_ascii_lowercase().as_str(),
        "docx" | "docm" | "xlsx" | "xlsm" | "pptx" | "pptm"
    ) {
        return;
    }
    if inspect_office(file, cancel, findings).is_err() {
        add(findings, FindingKind::UninspectedContainer, None);
    }
}

fn inspect_office(
    file: &mut (impl Read + Seek),
    cancel: &AtomicBool,
    findings: &mut Vec<Finding>,
) -> std::io::Result<()> {
    use crate::core::archive::{ArchiveLimits, preflight_zip};
    use std::io;

    preflight_zip(
        file,
        ArchiveLimits {
            max_entries: 4096,
            ..ArchiveLimits::default()
        },
    )?;
    let mut zip = zip::ZipArchive::new(file).map_err(io::Error::other)?;
    if zip.has_duplicate_names() || zip.has_overlapping_entries().map_err(io::Error::other)? {
        return Err(io::Error::other("Ambiguous Office ZIP layout"));
    }
    let mut remaining = INSPECTION_BYTES;
    for index in 0..zip.len() {
        super::check_cancelled(cancel)?;
        let mut entry = zip.by_index(index).map_err(io::Error::other)?;
        let name = entry.name().map_err(io::Error::other)?.to_ascii_lowercase();
        if name.starts_with("docprops/") || name.contains("/comments") {
            add(findings, FindingKind::DocumentMetadata, None);
        }
        if name.contains("/embeddings/") || name.ends_with("vbaproject.bin") {
            add(findings, FindingKind::EmbeddedContent, None);
        }
        if !name.ends_with(".rels") {
            continue;
        }
        let length = usize::try_from(entry.size()).map_err(io::Error::other)?;
        if length > remaining || entry.encrypted() {
            return Err(io::Error::other(
                "Office metadata inspection limit exceeded",
            ));
        }
        let mut xml = Vec::new();
        (&mut entry).take(length as u64 + 1).read_to_end(&mut xml)?;
        if xml.len() != length {
            return Err(io::Error::other("Office relationship size changed"));
        }
        remaining -= length;
        let xml = std::str::from_utf8(&xml).map_err(io::Error::other)?;
        if xml.contains("External") && xml.contains("TargetMode") {
            add(findings, FindingKind::ExternalDependency, None);
        }
    }
    Ok(())
}

pub(super) fn inspect_dependencies(
    source: &str,
    output: &str,
    contents: Option<&[u8]>,
    delivered: &HashSet<&str>,
    findings: &mut Vec<Finding>,
) -> DependencyCoverage {
    if ![source, output].iter().any(|path| {
        Path::new(path)
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("gltf"))
    }) {
        return DependencyCoverage::UnsupportedFormat;
    }

    let Some(doc) = contents.and_then(|bytes| serde_json::from_slice::<Value>(bytes).ok()) else {
        add(findings, FindingKind::UnresolvedDependency, None);
        return DependencyCoverage::Unresolved;
    };
    if doc.pointer("/asset/version").and_then(Value::as_str) != Some("2.0") {
        add(findings, FindingKind::UnresolvedDependency, None);
        return DependencyCoverage::Unresolved;
    }

    let mut processed = 0;
    let mut unresolved = false;
    for field in ["buffers", "images"] {
        let Some(entries) = doc.get(field) else {
            continue;
        };
        let Some(entries) = entries.as_array() else {
            add(findings, FindingKind::UnresolvedDependency, None);
            unresolved = true;
            continue;
        };
        for entry in entries {
            processed += 1;
            if processed > MAX_REFERENCES {
                add(findings, FindingKind::UnresolvedDependency, None);
                return DependencyCoverage::Unresolved;
            }
            match entry.get("uri").and_then(Value::as_str) {
                Some(uri)
                    if uri
                        .get(..5)
                        .is_some_and(|p| p.eq_ignore_ascii_case("data:")) => {}
                Some(uri) => unresolved |= inspect_reference(output, uri, delivered, findings),
                None if field == "images"
                    && entry.get("bufferView").and_then(Value::as_u64).is_some() => {}
                None => {
                    add(findings, FindingKind::UnresolvedDependency, None);
                    unresolved = true;
                }
            }
        }
    }

    if unresolved {
        DependencyCoverage::Unresolved
    } else {
        DependencyCoverage::Inspected
    }
}

fn inspect_reference(
    output: &str,
    uri: &str,
    delivered: &HashSet<&str>,
    findings: &mut Vec<Finding>,
) -> bool {
    if uri.starts_with(['/', '\\']) || uri.split('/').next().is_some_and(|part| part.contains(':'))
    {
        add(findings, FindingKind::ExternalDependency, None);
        return false;
    }
    if uri.is_empty()
        || uri.len() > 4096
        || uri.contains(['%', '?', '#', '\\'])
        || uri.chars().any(char::is_control)
    {
        add(findings, FindingKind::UnresolvedDependency, None);
        return true;
    }

    let mut parts: Vec<&str> = output.split('/').collect();
    parts.pop();
    for part in uri.split('/') {
        match part {
            "" | "." => {}
            ".." if parts.pop().is_none() => {
                add(findings, FindingKind::ExternalDependency, None);
                return false;
            }
            ".." => {}
            name => parts.push(name),
        }
    }

    let target = parts.join("/");
    if crate::core::archive::validate_entry_path(&target, false).is_err() {
        add(findings, FindingKind::UnresolvedDependency, None);
        return true;
    }
    if !delivered.contains(target.as_str()) {
        add(findings, FindingKind::MissingDependency, Some(target));
    }
    false
}

fn add(findings: &mut Vec<Finding>, kind: FindingKind, dependency: Option<String>) {
    let finding = Finding { kind, dependency };
    if !findings.contains(&finding) {
        findings.push(finding);
    }
}
