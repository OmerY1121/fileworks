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
    if windows_hidden(metadata) {
        add(&mut findings, FindingKind::HiddenPath, None);
    }

    for path in [source, output] {
        inspect_path(path, &mut findings);
    }
    findings
}

fn inspect_path(path: &str, findings: &mut Vec<Finding>) {
    if path.split('/').any(|part| part.starts_with('.')) {
        add(findings, FindingKind::HiddenPath, None);
    }
    let name = path.rsplit('/').next().unwrap_or(path).to_ascii_lowercase();
    if [".tmp", ".bak", ".swp", "~"]
        .iter()
        .any(|suffix| name.ends_with(suffix))
        || name.starts_with("~$")
    {
        add(findings, FindingKind::TemporaryFile, None);
    }
    if name == ".env"
        || name.starts_with(".env.")
        || [".pem", ".key", ".pfx", ".p12"]
            .iter()
            .any(|suffix| name.ends_with(suffix))
        || matches!(name.as_str(), "id_rsa" | "id_ed25519" | "credentials.json")
    {
        add(findings, FindingKind::SensitiveFilename, None);
    }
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
        Err(_) => return inspect_binary_strings(prefix, findings),
    };
    if text.contains('\0') {
        return inspect_binary_strings(prefix, findings);
    }
    inspect_text_markers(text, findings);
    if complete {
        ContentCoverage::CompleteUtf8
    } else {
        ContentCoverage::Utf8Prefix
    }
}

fn inspect_binary_strings(bytes: &[u8], findings: &mut Vec<Finding>) -> ContentCoverage {
    for run in bytes.split(|byte| !byte.is_ascii_graphic() && *byte != b' ') {
        if run.len() >= 8
            && let Ok(text) = std::str::from_utf8(run)
        {
            inspect_text_markers(text, findings);
        }
    }
    ContentCoverage::NonUtf8OrBinary
}

fn inspect_text_markers(text: &str, findings: &mut Vec<Finding>) {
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
    let office = matches!(
        extension.to_ascii_lowercase().as_str(),
        "docx" | "docm" | "xlsx" | "xlsm" | "pptx" | "pptm"
    );
    if office {
        if inspect_office(file, cancel, findings).is_err() {
            add(findings, FindingKind::UninspectedContainer, None);
        }
    } else if extension.eq_ignore_ascii_case("zip") || prefix.starts_with(b"PK\x03\x04") {
        let mut bytes = INSPECTION_BYTES;
        let mut entries = 256;
        if inspect_zip_contents(file, cancel, findings, 0, &mut bytes, &mut entries).is_err() {
            add(findings, FindingKind::UninspectedContainer, None);
        }
    }
}

// Keep one decompression and entry budget across every nesting level.
fn inspect_zip_contents(
    mut file: &mut dyn ArchiveReader,
    cancel: &AtomicBool,
    findings: &mut Vec<Finding>,
    depth: usize,
    remaining: &mut usize,
    entries: &mut usize,
) -> std::io::Result<()> {
    use crate::core::archive::{ArchiveLimits, preflight_zip};
    use std::io::{self, Cursor};
    if *entries == 0 || depth > 2 {
        return Err(io::Error::other("ZIP inspection budget reached"));
    }
    preflight_zip(
        &mut file,
        ArchiveLimits {
            max_entries: *entries as u64,
            ..ArchiveLimits::default()
        },
    )?;
    let mut zip = zip::ZipArchive::new(file).map_err(io::Error::other)?;
    if zip.has_duplicate_names() || zip.has_overlapping_entries().map_err(io::Error::other)? {
        return Err(io::Error::other("Ambiguous ZIP layout"));
    }
    *entries = entries
        .checked_sub(zip.len())
        .ok_or_else(|| io::Error::other("ZIP entry budget reached"))?;
    for i in 0..zip.len() {
        super::check_cancelled(cancel)?;
        let mut member = zip.by_index(i).map_err(io::Error::other)?;
        let name = member.name().map_err(io::Error::other)?.into_owned();
        inspect_path(&name, findings);
        if member.is_dir() {
            continue;
        }
        let size = usize::try_from(member.size()).map_err(io::Error::other)?;
        if size > *remaining
            || member.compressed_size() > INSPECTION_BYTES as u64
            || member.encrypted()
        {
            add(findings, FindingKind::UninspectedContainer, None);
            continue;
        }
        let mut data = Vec::new();
        (&mut member).take(size as u64 + 1).read_to_end(&mut data)?;
        if data.len() != size {
            return Err(io::Error::other("ZIP member size mismatch"));
        }
        *remaining -= size;
        if name.to_ascii_lowercase().ends_with(".zip") || data.starts_with(b"PK\x03\x04") {
            if inspect_zip_contents(
                &mut Cursor::new(data),
                cancel,
                findings,
                depth + 1,
                remaining,
                entries,
            )
            .is_err()
            {
                add(findings, FindingKind::UninspectedContainer, None);
            }
        } else if inspect_content(&data, true, findings) == ContentCoverage::NonUtf8OrBinary {
            add(findings, FindingKind::UninspectedContainer, None);
        }
    }
    Ok(())
}

trait ArchiveReader: Read + Seek {}
impl<T: Read + Seek> ArchiveReader for T {}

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
    if Path::new(source)
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("obj"))
    {
        let Some(text) = contents.and_then(|data| std::str::from_utf8(data).ok()) else {
            add(findings, FindingKind::UnresolvedDependency, None);
            return DependencyCoverage::Unresolved;
        };
        let mut count = 0;
        let mut unresolved = false;
        for line in text.lines() {
            let mut words = line
                .split('#')
                .next()
                .unwrap_or_default()
                .split_whitespace();
            if words.next() != Some("mtllib") {
                continue;
            }
            let mut found = false;
            for reference in words {
                count += 1;
                found = true;
                if count > MAX_REFERENCES || reference.contains(['\\', '"', '\'']) {
                    add(findings, FindingKind::UnresolvedDependency, None);
                    return DependencyCoverage::Unresolved;
                }
                unresolved |= inspect_reference(output, reference, delivered, findings);
            }
            if !found {
                add(findings, FindingKind::UnresolvedDependency, None);
                unresolved = true;
            }
        }
        return if unresolved {
            DependencyCoverage::Unresolved
        } else {
            DependencyCoverage::Inspected
        };
    }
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

#[cfg(test)]
mod container_tests {
    use super::*;
    use std::io::{Cursor, Write};

    fn archive(name: &str, contents: &[u8]) -> Vec<u8> {
        let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
        writer
            .start_file(name, zip::write::SimpleFileOptions::default())
            .unwrap();
        writer.write_all(contents).unwrap();
        writer.finish().unwrap().into_inner()
    }

    #[test]
    fn nested_secret_and_uninspected_oversize_member_are_reported() {
        for (data, kind) in [
            (
                archive("inner.zip", &archive(".env", b"PASSWORD=example")),
                FindingKind::CredentialAssignment,
            ),
            (
                archive("big.txt", &vec![0; INSPECTION_BYTES + 1]),
                FindingKind::UninspectedContainer,
            ),
        ] {
            let mut findings = Vec::new();
            inspect_metadata(
                "package.zip",
                &data,
                &mut Cursor::new(&data),
                &AtomicBool::new(false),
                &mut findings,
            );
            assert!(findings.iter().any(|finding| finding.kind == kind));
        }
    }

    #[test]
    fn binary_markers_are_reported_without_disclosing_the_value() {
        let mut findings = Vec::new();
        let coverage = inspect_content(b"\xff\x00PASSWORD=sample\x00", true, &mut findings);
        assert_eq!(coverage, ContentCoverage::NonUtf8OrBinary);
        assert_eq!(
            findings,
            [Finding {
                kind: FindingKind::CredentialAssignment,
                dependency: None
            }]
        );
    }

    #[test]
    fn obj_material_paths_are_relative_to_delivered_model() {
        let mut findings = Vec::new();
        let coverage = inspect_dependencies(
            "a.obj",
            "mesh/a.obj",
            Some(b"mtllib ok.mtl missing.mtl"),
            &HashSet::from(["mesh/ok.mtl"]),
            &mut findings,
        );
        assert_eq!(coverage, DependencyCoverage::Inspected);
        assert_eq!(findings.len(), 1);
        assert_eq!(findings[0].dependency.as_deref(), Some("mesh/missing.mtl"));
    }
}
