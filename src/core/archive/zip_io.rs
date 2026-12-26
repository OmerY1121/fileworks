use super::disk_space::{ensure_space, seekable_space_writer};
use super::progress::{checkpoint, copy_stream, record_entry};
use super::safety::SourceMemoryBudget;
use super::{ArchiveBudget, ArchiveLimits, invalid, validate_entry_path};
use crate::core::directory_move::directory_identity;
use crate::core::hashing::{open_checked, verify_checked};
use crate::core::identity::{FileIdentity, identity_from_handle};
use crate::core::operations::validate_destination;

use std::collections::HashSet;
use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use tempfile::NamedTempFile;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CompressionLevel {
    Store,
    Fast,
    #[default]
    Balanced,
    Maximum,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArchiveResult {
    pub destination: PathBuf,
    pub entries: u64,
    pub original_bytes: u64,
    pub archive_bytes: u64,
}

pub(super) struct SourceEntry {
    pub(super) path: PathBuf,
    pub(super) name: String,
    pub(super) directory: bool,
    pub(super) bytes: u64,
    pub(super) identity: FileIdentity,
}

pub(super) struct SourcePlan {
    pub(super) entries: Vec<SourceEntry>,
    names: HashSet<String>,
    pub(super) budget: ArchiveBudget,
    memory: SourceMemoryBudget,
}

impl SourcePlan {
    fn new(limits: ArchiveLimits) -> Self {
        Self {
            entries: Vec::new(),
            names: HashSet::new(),
            budget: ArchiveBudget::new(limits),
            memory: SourceMemoryBudget::default(),
        }
    }

    fn collect(&mut self, path: &Path, name: String, depth: usize) -> io::Result<()> {
        checkpoint()?;

        if depth > 64 {
            return Err(invalid("Archive directory depth exceeded"));
        }

        let metadata = fs::symlink_metadata(path)?;

        if metadata.file_type().is_symlink() {
            return Err(invalid("Symbolic links are unsupported"));
        }

        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;

            if metadata.file_attributes() & 0x400 != 0 {
                return Err(invalid("Reparse points are unsupported"));
            }
        }

        let directory = metadata.is_dir();

        validate_entry_path(&name, directory)?;

        let key = name.to_lowercase();

        let path_bytes = path
            .as_os_str()
            .len()
            .checked_add(name.len())
            .and_then(|size| size.checked_add(key.len()))
            .ok_or_else(|| invalid("Source metadata overflow"))?;

        self.memory.reserve(path_bytes)?;

        if !self.names.insert(key) {
            return Err(invalid("Conflicting archive entry names"));
        }

        if directory {
            let identity = directory_identity(path)?;

            self.budget.reserve_entry(0)?;

            self.entries.push(SourceEntry {
                path: path.to_owned(),
                name: name.clone(),
                directory: true,
                bytes: 0,
                identity: identity.clone(),
            });

            for child in fs::read_dir(path)? {
                let child = child?;

                let filename = child
                    .file_name()
                    .into_string()
                    .map_err(|_| invalid("Invalid Unicode filename"))?;

                self.collect(&child.path(), format!("{name}/{filename}"), depth + 1)?;
            }

            if directory_identity(path)? != identity {
                return Err(invalid("Source directory changed"));
            }
        } else {
            let (file, metadata) = open_checked(path)?;

            self.budget.reserve_entry(metadata.len())?;

            self.entries.push(SourceEntry {
                path: path.to_owned(),
                name,
                directory: false,
                bytes: metadata.len(),
                identity: identity_from_handle(&file)?,
            });
        }

        Ok(())
    }
}

pub(super) fn plan_sources(
    sources: &[PathBuf],
    parent: Option<&Path>,
    limits: ArchiveLimits,
) -> io::Result<SourcePlan> {
    if sources.is_empty() {
        return Err(invalid("No archive sources selected"));
    }

    let mut plan = SourcePlan::new(limits);

    for source in sources {
        let source = std::path::absolute(source)?;

        let name = source
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or_else(|| invalid("Invalid source filename"))?
            .to_owned();

        let metadata = fs::symlink_metadata(&source)?;

        if metadata.is_dir()
            && let Some(parent) = parent
            && parent.starts_with(fs::canonicalize(&source)?)
        {
            return Err(invalid("Cannot create archive inside source directory"));
        }

        plan.collect(&source, name, 0)?;
    }

    Ok(plan)
}

pub fn create_zip(
    sources: &[PathBuf],
    destination: &Path,
    compression: CompressionLevel,
    limits: ArchiveLimits,
) -> io::Result<ArchiveResult> {
    create_zip_inner(sources, destination, compression, limits, None)
}

/// Create a one-file ZIP from an independently reviewed content fingerprint.
pub(crate) fn create_reviewed_zip(
    source: &Path,
    destination: &Path,
    fingerprint: &crate::core::identity::FileFingerprint,
    parent: &FileIdentity,
) -> io::Result<ArchiveResult> {
    let limits = ArchiveLimits {
        max_entries: 1,
        max_file_bytes: fingerprint.bytes.max(1),
        max_total_bytes: fingerprint.bytes.max(1),
    };
    create_zip_inner(
        &[source.to_owned()],
        destination,
        CompressionLevel::Balanced,
        limits,
        Some((fingerprint, parent)),
    )
}

fn create_zip_inner(
    sources: &[PathBuf],
    destination: &Path,
    compression: CompressionLevel,
    limits: ArchiveLimits,
    expected: Option<(&crate::core::identity::FileFingerprint, &FileIdentity)>,
) -> io::Result<ArchiveResult> {
    if sources.is_empty() {
        return Err(invalid("No archive sources selected"));
    }

    let destination = std::path::absolute(destination)?;

    validate_destination(&destination)?;

    let parent = fs::canonicalize(
        destination
            .parent()
            .ok_or_else(|| invalid("Missing destination parent"))?,
    )?;

    let destination = parent.join(
        destination
            .file_name()
            .ok_or_else(|| invalid("Missing archive filename"))?,
    );

    let parent_identity = directory_identity(&parent)?;

    let plan = plan_sources(sources, Some(&parent), limits)?;

    if let Some((expected, directory)) = expected
        && (&parent_identity != directory
            || !matches!(plan.entries.as_slice(), [entry] if !entry.directory && entry.identity == expected.identity && entry.bytes == expected.bytes))
    {
        return Err(invalid("Reviewed ZIP source or destination changed"));
    }
    super::progress::set_totals(plan.budget.bytes(), plan.entries.len() as u64);

    let (method, level) = match compression {
        CompressionLevel::Store => (CompressionMethod::Stored, None),
        CompressionLevel::Fast => (CompressionMethod::Deflated, Some(1)),
        CompressionLevel::Balanced => (CompressionMethod::Deflated, Some(6)),
        CompressionLevel::Maximum => (CompressionMethod::Deflated, Some(9)),
    };

    checkpoint()?;
    ensure_space(&parent, 1)?;

    let mut temporary = NamedTempFile::new_in(&parent)?;

    {
        let guarded = seekable_space_writer(temporary.as_file_mut(), &parent);

        let mut writer = ZipWriter::new(guarded);

        for entry in &plan.entries {
            checkpoint()?;
            if entry.directory {
                if directory_identity(&entry.path)? != entry.identity {
                    return Err(invalid("Source directory changed"));
                }

                writer
                    .add_directory(
                        format!("{}/", entry.name),
                        SimpleFileOptions::default().compression_method(CompressionMethod::Stored),
                    )
                    .map_err(io::Error::other)?;

                record_entry();
                continue;
            }

            let (mut file, metadata) = open_checked(&entry.path)?;

            if metadata.len() != entry.bytes || identity_from_handle(&file)? != entry.identity {
                return Err(invalid("Source file changed"));
            }

            let options = SimpleFileOptions::default()
                .compression_method(method)
                .compression_level(level)
                .large_file(true);

            writer
                .start_file(entry.name.as_str(), options)
                .map_err(io::Error::other)?;

            let limit = entry
                .bytes
                .checked_add(1)
                .ok_or_else(|| invalid("Archive size overflow"))?;

            let copied = copy_stream(&mut (&mut file).take(limit), &mut writer)?;

            if copied != entry.bytes {
                return Err(invalid("Source file size changed"));
            }

            verify_checked(&entry.path, &file, &metadata)?;

            record_entry();
        }

        writer.finish().map_err(io::Error::other)?;
    }

    temporary.as_file().sync_all()?;

    super::zip_extract::validate_created_zip(temporary.as_file_mut(), limits)?;

    if let Some((expected, _)) = expected {
        use crate::core::hashing::{HashAlgorithm, hash_snapshot};
        let mut archive =
            zip::ZipArchive::new(temporary.as_file_mut()).map_err(io::Error::other)?;
        let member = archive.by_index(0).map_err(io::Error::other)?;
        if hash_snapshot(member, expected.bytes, HashAlgorithm::Blake3)? != expected.hash {
            return Err(invalid("Reviewed ZIP content changed"));
        }
    }
    let archive_bytes = temporary.as_file().metadata()?.len();

    if directory_identity(&parent)? != parent_identity {
        return Err(invalid("Destination directory changed"));
    }

    validate_destination(&destination)?;
    ensure_space(&parent, 0)?;
    checkpoint()?;

    temporary
        .persist_noclobber(&destination)
        .map_err(|error| error.error)?;

    Ok(ArchiveResult {
        destination,
        entries: plan.budget.entries(),
        original_bytes: plan.budget.bytes(),
        archive_bytes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use zip::ZipArchive;

    fn create(sources: &[PathBuf], destination: &Path) -> io::Result<ArchiveResult> {
        create_zip(
            sources,
            destination,
            CompressionLevel::Balanced,
            ArchiveLimits::default(),
        )
    }

    #[test]
    fn creates_single_file_zip() {
        let fixture = tempfile::tempdir().unwrap();
        let source = fixture.path().join("document.txt");
        let output = fixture.path().join("document.zip");

        fs::write(&source, b"FileWorks").unwrap();

        let result = create(std::slice::from_ref(&source), &output).unwrap();

        assert_eq!(result.entries, 1);
        assert_eq!(result.original_bytes, 9);
        assert!(result.archive_bytes > 0);

        let mut archive = ZipArchive::new(fs::File::open(output).unwrap()).unwrap();

        let mut content = String::new();

        archive
            .by_name("document.txt")
            .unwrap()
            .read_to_string(&mut content)
            .unwrap();

        assert_eq!(content, "FileWorks");
        assert!(source.exists());
    }

    #[test]
    fn creates_multiple_file_zip() {
        let fixture = tempfile::tempdir().unwrap();

        let first = fixture.path().join("first.txt");
        let second = fixture.path().join("second.txt");
        let output = fixture.path().join("files.zip");

        fs::write(&first, b"first").unwrap();
        fs::write(&second, b"second").unwrap();

        let result = create(&[first, second], &output).unwrap();

        assert_eq!(result.entries, 2);
        assert_eq!(result.original_bytes, 11);
    }

    #[test]
    fn preserves_nested_and_empty_directories() {
        let fixture = tempfile::tempdir().unwrap();

        let source = fixture.path().join("documents");
        let output = fixture.path().join("documents.zip");

        fs::create_dir_all(source.join("empty")).unwrap();
        fs::create_dir_all(source.join("nested")).unwrap();

        fs::write(source.join("nested").join("report.txt"), b"report").unwrap();

        let result = create(&[source], &output).unwrap();

        assert_eq!(result.entries, 4);

        let mut archive = ZipArchive::new(fs::File::open(output).unwrap()).unwrap();

        assert!(archive.by_name("documents/empty/").unwrap().is_dir());

        assert!(
            archive
                .by_name("documents/nested/report.txt")
                .unwrap()
                .is_file()
        );
    }

    #[test]
    fn preserves_unicode_names() {
        let fixture = tempfile::tempdir().unwrap();

        let source = fixture.path().join("Türkçe.txt");
        let output = fixture.path().join("unicode.zip");

        fs::write(&source, b"test").unwrap();

        create(&[source], &output).unwrap();

        let mut archive = ZipArchive::new(fs::File::open(output).unwrap()).unwrap();

        assert!(archive.by_name("Türkçe.txt").is_ok());
    }

    #[test]
    fn refuses_existing_destination() {
        let fixture = tempfile::tempdir().unwrap();

        let source = fixture.path().join("source.txt");
        let output = fixture.path().join("existing.zip");

        fs::write(&source, b"source").unwrap();
        fs::write(&output, b"original").unwrap();

        assert!(create(&[source], &output).is_err());
        assert_eq!(fs::read(output).unwrap(), b"original");
    }

    #[test]
    fn refuses_archive_inside_source() {
        let fixture = tempfile::tempdir().unwrap();

        let source = fixture.path().join("documents");

        fs::create_dir(&source).unwrap();

        let output = source.join("output.zip");

        assert!(create(&[source], &output).is_err());
        assert!(!output.exists());
    }

    #[test]
    fn refuses_conflicting_source_names() {
        let fixture = tempfile::tempdir().unwrap();

        let first = fixture.path().join("first");
        let second = fixture.path().join("second");

        fs::create_dir(&first).unwrap();
        fs::create_dir(&second).unwrap();

        let a = first.join("same.txt");
        let b = second.join("same.txt");

        fs::write(&a, b"first").unwrap();
        fs::write(&b, b"second").unwrap();

        let output = fixture.path().join("output.zip");

        assert!(create(&[a, b], &output).is_err());
        assert!(!output.exists());
    }

    #[test]
    fn enforces_archive_size_limits() {
        let fixture = tempfile::tempdir().unwrap();

        let source = fixture.path().join("source.txt");
        let output = fixture.path().join("output.zip");

        fs::write(&source, b"123456789").unwrap();

        let limits = ArchiveLimits {
            max_entries: 10,
            max_file_bytes: 5,
            max_total_bytes: 10,
        };

        assert!(create_zip(&[source], &output, CompressionLevel::Store, limits,).is_err());

        assert!(!output.exists());
    }

    #[test]
    fn rejects_empty_source_list() {
        let fixture = tempfile::tempdir().unwrap();
        let output = fixture.path().join("empty.zip");

        assert!(create(&[], &output).is_err());
        assert!(!output.exists());
    }
}
