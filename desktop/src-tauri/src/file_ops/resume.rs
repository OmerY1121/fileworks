// Restart only on a fresh user request. State is private, staged bytes stay on the target volume.
use super::*;
use crate::{progress::Control, workspace_actions::checked};
use fileonaut::core::{
    directory_move::directory_identity,
    hashing::{HashAlgorithm, hash_reader},
    identity::{FileIdentity, file_identity, fingerprint_file, identity_from_handle},
    journal::{OperationKind, OperationOutcome},
    operations::{CopyPhase, CopyProgress},
};
use std::{
    collections::BTreeMap,
    io::{Read, Write},
    sync::atomic::Ordering,
    time::Instant,
};

type Tree = BTreeMap<PathBuf, (FileIdentity, u64, Option<String>)>;
fn digest(bytes: &[u8]) -> io::Result<String> {
    hash_reader(bytes, HashAlgorithm::Blake3)
}
fn snapshot(root: &Path, path: &Path) -> io::Result<Tree> {
    if checked(root, path)?.is_dir() {
        return crate::workspace_actions::snapshot(root, path);
    }
    let f = fingerprint_file(path)?;
    Ok(BTreeMap::from([(
        PathBuf::new(),
        (f.identity, f.bytes, Some(f.hash)),
    )]))
}
fn here(root: &Path, rel: &Path) -> PathBuf {
    if rel.as_os_str().is_empty() {
        root.to_owned()
    } else {
        root.join(rel)
    }
}

#[derive(Serialize, Deserialize)]
struct Session {
    digest: String,
    stage: PathBuf,
    parent: FileIdentity,
    id: FileIdentity,
    active: Option<(PathBuf, FileIdentity)>,
}
fn save(path: &Path, record: &Session) -> io::Result<()> {
    let mut f =
        tempfile::NamedTempFile::new_in(path.parent().ok_or_else(|| invalid("Missing state"))?)?;
    serde_json::to_writer(&mut f, record)?;
    f.as_file().sync_all()?;
    f.persist(path).map_err(|e| e.error)?;
    Ok(())
}
fn interrupted(control: &Control) -> io::Result<()> {
    if control.cancel.load(Ordering::Relaxed) {
        Err(io::Error::other("Transfer paused"))
    } else {
        Ok(())
    }
}
// Compare in lockstep, stopping at the first mismatch. Both handles remain
// positioned at the exact resume offset, including short reads.
fn verify_prefix(
    source: &mut impl Read,
    staged: &mut impl Read,
    mut remaining: u64,
    control: &Control,
) -> io::Result<()> {
    let mut a = vec![0; 128 * 1024];
    let mut b = vec![0; a.len()];
    while remaining > 0 {
        interrupted(control)?;
        let n = remaining.min(a.len() as u64) as usize;
        source.read_exact(&mut a[..n])?;
        staged.read_exact(&mut b[..n])?;
        if a[..n] != b[..n] {
            return Err(invalid("Partial copy does not match source"));
        }
        remaining -= n as u64;
    }
    Ok(())
}

fn file(
    root: &Path,
    src: &Path,
    dst: &Path,
    approved: (&FileIdentity, u64),
    expected: &FileIdentity,
    control: &Control,
    progress: impl FnMut(u64),
) -> io::Result<()> {
    if !checked(root, dst)?.is_file() {
        return Err(invalid("Invalid stage"));
    }
    if !checked(root, src)?.is_file() || approved.0 == expected {
        return Err(invalid("Invalid resume source"));
    }
    let mut reader = fs::File::open(src)?;
    let unchanged = || -> io::Result<bool> {
        Ok(identity_from_handle(&reader)? == *approved.0
            && file_identity(src)? == *approved.0
            && reader.metadata()?.len() == approved.1)
    };
    if !unchanged()? {
        return Err(invalid("Resume source changed"));
    }
    let mut out = fs::OpenOptions::new().read(true).append(true).open(dst)?;
    if identity_from_handle(&out)? != *expected || file_identity(dst)? != *expected {
        return Err(invalid("Staged file changed"));
    }
    let n = out.metadata()?.len();
    let total = approved.1;
    if n > total {
        return Err(invalid("Partial copy does not match source"));
    }
    verify_prefix(&mut reader, &mut out, n, control)?;
    interrupted(control)?;
    if file_identity(src)? != *approved.0
        || reader.metadata()?.len() != total
        || file_identity(dst)? != *expected
        || out.metadata()?.len() != n
    {
        return Err(invalid("Transfer changed during prefix verification"));
    }
    stream_remaining(&mut reader, &mut out, n, total, control, progress)?;
    interrupted(control)?;
    out.sync_all()
}
fn stream_remaining(
    reader: &mut impl Read,
    out: &mut impl Write,
    n: u64,
    total: u64,
    control: &Control,
    mut progress: impl FnMut(u64),
) -> io::Result<()> {
    let mut count = n;
    progress(n);
    let mut buf = vec![0; 256 * 1024];
    while count < total {
        interrupted(control)?;
        let limit = (total - count).min(buf.len() as u64) as usize;
        reader.read_exact(&mut buf[..limit])?;
        out.write_all(&buf[..limit])?;
        count += limit as u64;
        progress(count);
    }
    Ok(())
}
#[cfg(test)]
fn copy(root: &Path, src: &Path, dst: &Path, control: &Control) -> io::Result<OperationResponse> {
    transfer(root, src, dst, control, None)
}
pub(super) fn transfer(
    root: &Path,
    src: &Path,
    dst: &Path,
    control: &Control,
    backup: Option<&Path>,
) -> io::Result<OperationResponse> {
    let replacement = if let Some(path) = backup {
        if !path.is_absolute() || !checked(root, dst)?.is_file() || !checked(root, src)?.is_file() {
            return Err(invalid("Invalid overwrite paths"));
        }
        crate::protected_data::protect(root, path)?;
        Some(fileonaut::core::overwrite::plan_overwrite(src, dst, path)?)
    } else {
        None
    };
    if !src.is_absolute() || !dst.is_absolute() || (replacement.is_none() && dst.try_exists()?) {
        return Err(invalid("Choose a new destination"));
    }
    let folder = checked(root, src)?.is_dir();
    if replacement.is_none() {
        if folder {
            batch::plan_directory_copy(src, dst)?;
        } else {
            operations::plan_copy(src, dst)?;
        }
    }
    let parent = dst
        .parent()
        .ok_or_else(|| invalid("Missing destination parent"))?;
    checked(root, parent)?;
    let parent_id = directory_identity(parent)?;
    let state = root.join("transfers");
    fs::create_dir_all(&state)?;
    let record = state.join(digest(&serde_json::to_vec(&(src, dst))?)?);
    let before = snapshot(root, src)?;
    let signature = if let Some(plan) = &replacement {
        digest(&serde_json::to_vec(&(
            &before,
            plan.backup(),
            plan.original(),
        ))?)?
    } else {
        digest(&serde_json::to_vec(&before)?)?
    };
    let total = before.values().map(|x| u128::from(x.1)).sum();
    let files = before.values().filter(|x| x.2.is_some()).count();
    let mut session: Session = if record.try_exists()? {
        let r: Session = serde_json::from_reader(fs::File::open(&record)?.take(32768))?;
        if r.digest != signature
            || r.stage.parent() != Some(parent)
            || r.parent != parent_id
            || checked(root, &r.stage)?.is_dir() != folder
            || (if folder {
                directory_identity(&r.stage)?
            } else {
                file_identity(&r.stage)?
            }) != r.id
        {
            return Err(invalid(
                "Source or destination changed. Choose another destination.",
            ));
        }
        r
    } else {
        let mut builder = tempfile::Builder::new();
        builder.prefix(".fileworks-resume-");
        let (stage, id) = if folder {
            let tmp = builder.tempdir_in(parent)?;
            let id = directory_identity(tmp.path())?;
            (tmp.keep(), id)
        } else {
            let tmp = builder.tempfile_in(parent)?;
            let id = file_identity(tmp.path())?;
            (tmp.keep().map_err(|e| e.error)?.1, id)
        };
        let r = Session {
            digest: signature,
            stage,
            parent: parent_id,
            id,
            active: None,
        };
        save(&record, &r)?;
        r
    };
    let started = Instant::now();
    let mut offset = 0u128;
    let mut done = 0;
    for (rel, (source_id, size, hash)) in &before {
        interrupted(control)?;
        let source = here(src, rel);
        let target = here(&session.stage, rel);
        let Some(hash) = hash else {
            if !target.try_exists()? {
                fs::create_dir(&target)?;
            }
            if !checked(root, &target)?.is_dir() {
                return Err(invalid("Staging folder changed"));
            }
            continue;
        };
        let id = if !folder {
            session.id.clone()
        } else if let Some((_, id)) = session.active.as_ref().filter(|(p, _)| p == rel) {
            id.clone()
        } else if target.try_exists()? {
            if !checked(root, &target)?.is_file() || fingerprint_file(&target)?.hash != *hash {
                return Err(invalid("Staged file changed"));
            }
            offset += u128::from(*size);
            done += 1;
            continue;
        } else {
            checked(
                root,
                target.parent().ok_or_else(|| invalid("Missing parent"))?,
            )?;
            let f = fs::File::create_new(&target)?;
            let id = identity_from_handle(&f)?;
            session.active = Some((rel.clone(), id.clone()));
            save(&record, &session)?;
            id
        };
        let mut first_sample = true;
        file(
            root,
            &source,
            &target,
            (source_id, *size),
            &id,
            control,
            |n| {
                if first_sample {
                    first_sample = false;
                    if let Ok(mut pace) = control.pace.lock() {
                        pace.resume_at(offset + u128::from(n));
                    }
                }
                control.copy_progress(
                    CopyProgress {
                        phase: CopyPhase::Copying,
                        bytes_copied: n,
                        total_bytes: *size,
                        elapsed: started.elapsed(),
                        bytes_per_second: 0.,
                        remaining_seconds: None,
                    },
                    &source,
                    offset,
                    done,
                    total,
                    files,
                )
            },
        )?;
        if fingerprint_file(&target)?.hash != *hash {
            return Err(invalid("Copy verification failed"));
        }
        if folder {
            session.active = None;
            save(&record, &session)?;
        }
        offset += u128::from(*size);
        done += 1;
    }
    interrupted(control)?;
    let after = snapshot(root, &session.stage)?;
    if before != snapshot(root, src)?
        || before.len() != after.len()
        || after[Path::new("")].0 != session.id
        || before.iter().any(|(name, (id, n, h))| {
            after
                .get(name)
                .is_none_or(|(other, m, v)| id == other || n != m || h != v)
        })
        || directory_identity(parent)? != session.parent
    {
        return Err(invalid("Copy verification failed"));
    }
    interrupted(control)?;
    let journal = Journal::open(root.join("journal"))?;
    if let Some(plan) = replacement {
        use fileonaut::core::overwrite::{OverwriteOutcome, publish_overwrite};
        let report = publish_overwrite(&journal, &plan, &session.stage, &session.id, || {
            interrupted(control)
        })?;
        match report.outcome {
            OverwriteOutcome::OriginalNotMoved(e) => return Err(e),
            OverwriteOutcome::BackupRetained(e) => {
                return Err(io::Error::other(format!(
                    "{} {}: {e}",
                    crate::localize("Check backup", "Yedeği kontrol edin"),
                    plan.backup().display()
                )));
            }
            OverwriteOutcome::Replaced(_) => {
                if let Some(e) = report.journal_error {
                    return Err(e);
                }
            }
        }
    } else if folder {
        let plan = directory_move::plan_directory_move(&session.stage, dst)?;
        let result = directory_move::execute_directory_move(&journal, &plan)?;
        result.result?;
        if let Some(e) = result.journal_error {
            return Err(e);
        }
    } else {
        let fingerprint = fingerprint_file(&session.stage)?;
        if fingerprint.identity != session.id
            || Some(&fingerprint.hash) != before[Path::new("")].2.as_ref()
        {
            return Err(invalid("Staged file changed"));
        }
        let id = journal.begin(OperationKind::Copy, src, Some(dst), fingerprint.bytes)?;
        let mut tmp = tempfile::TempPath::try_from_path(&session.stage)?;
        tmp.disable_cleanup(true);
        if let Err(e) = tmp.persist_noclobber(dst) {
            journal.finish(
                &id,
                OperationOutcome::Partial,
                None,
                Some(e.error.to_string()),
            )?;
            return Err(e.error);
        }
        journal.finish_with_fingerprint(
            &id,
            OperationOutcome::Completed,
            Some(fingerprint.hash.clone()),
            None,
            Some(fingerprint),
        )?;
    }
    fs::remove_file(record)?;
    Ok(OperationResponse {
        completed: true,
        message: format!(
            "{} · {done}/{files} · {total} B",
            crate::localize("Verified", "Doğrulandı")
        ),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn interrupted_file_and_folder_revalidate_and_resume() {
        let t = tempfile::tempdir().unwrap();
        let state = tempfile::tempdir().unwrap();
        for folder in [false, true] {
            let src = t.path().join(format!("input{folder}"));
            let dst = t.path().join(format!("target{folder}"));
            let path = if folder {
                fs::create_dir(&src).unwrap();
                src.join("a")
            } else {
                src.clone()
            };
            fs::write(&path, b"abc").unwrap();
            let c = Control::new("test".into(), true);
            c.cancel.store(true, Ordering::Relaxed);
            assert!(copy(state.path(), &src, &dst, &c).is_err());
            assert!(!dst.exists());
            c.cancel.store(false, Ordering::Relaxed);
            let result = copy(state.path(), &src, &dst, &c).unwrap();
            assert!(result.completed);
            assert_eq!(
                fs::read(if folder { dst.join("a") } else { dst.clone() }).unwrap(),
                b"abc"
            );
            assert!(copy(state.path(), &src, &dst, &c).is_err());
        }
    }
    #[test]
    fn paused_replacement_preserves_destination_and_rejects_stale_retry() {
        let temp = tempfile::tempdir().unwrap();
        let state = tempfile::tempdir().unwrap();
        let p = temp.path();
        let src = p.join("source");
        let dst = p.join("dest");
        let backup = p.join("backup");
        fs::write(&src, b"new").unwrap();
        fs::write(&dst, b"old").unwrap();
        let c = Control::new("test".into(), true);
        let run = || transfer(state.path(), &src, &dst, &c, Some(&backup));
        c.cancel.store(true, Ordering::Relaxed);
        assert!(run().is_err());
        assert!(!backup.exists());
        assert_eq!(fs::read(&dst).unwrap(), b"old");
        c.cancel.store(false, Ordering::Relaxed);
        fs::write(&dst, b"changed").unwrap();
        assert!(run().is_err());
        assert!(!backup.exists());
        fs::write(&dst, b"old").unwrap();
        assert!(run().unwrap().completed);
        assert_eq!(fs::read(&dst).unwrap(), b"new");
        assert_eq!(fs::read(backup).unwrap(), b"old");
    }
    #[test]
    #[cfg(target_os = "linux")]
    fn full_device_keeps_last_progress_then_resumes() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path();
        let a = p.join("input");
        let b = p.join("stage");
        fs::write(&a, b"abcdef").unwrap();
        fs::write(&b, b"abc").unwrap();
        let control = Control::new("disk".into(), true);
        let mut progress = Vec::new();
        let mut out = fs::OpenOptions::new()
            .write(true)
            .open("/dev/full")
            .unwrap();
        let err = stream_remaining(&mut &b"def"[..], &mut out, 3, 6, &control, |n| {
            progress.push(n)
        })
        .unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::StorageFull);
        assert_eq!(progress, [3]);
        file(
            &p.join("state"),
            &a,
            &b,
            (&file_identity(&a).unwrap(), 6),
            &file_identity(&b).unwrap(),
            &control,
            |n| progress.push(n),
        )
        .unwrap();
        assert_eq!(progress, [3, 3, 6]);
        assert_eq!(fs::read(&b).unwrap(), b"abcdef");
    }
    #[test]
    fn prefix_check_stops_before_read_on_pause_and_rejects_truncation() {
        let c = Control::new("test".into(), true);
        let data = vec![42; 131073];
        let mut source = &data[..];
        c.cancel.store(true, Ordering::Relaxed);
        assert!(verify_prefix(&mut source, &mut &data[..], 131073, &c).is_err());
        assert_eq!(source.len(), data.len());
        c.cancel.store(false, Ordering::Relaxed);
        assert!(verify_prefix(&mut source, &mut &data[..131072], 131073, &c).is_err());
        let mut source = &data[..];
        verify_prefix(&mut source, &mut &data[..], 131072, &c).unwrap();
        assert_eq!(source.len(), 1);
    }
    #[test]
    fn changed_resume_source_never_appends_even_if_prefix_matches() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("state");
        let src = dir.path().join("src");
        let dst = dir.path().join("dst");
        fs::write(&src, b"abcdef").unwrap();
        fs::write(&dst, b"abc").unwrap();
        let id = file_identity(&src).unwrap();
        let staged = file_identity(&dst).unwrap();
        let control = Control::new("test".into(), true);
        let resume = || {
            file(&root, &src, &dst, (&id, 6), &staged, &control, |_| {
                panic!("unexpected write")
            })
        };
        fs::write(&src, b"abcdefg").unwrap();
        assert!(resume().is_err());
        fs::rename(&src, dir.path().join("original")).unwrap();
        fs::write(&src, b"abcXYZ").unwrap();
        assert!(resume().is_err());
        assert_eq!(fs::read(dst).unwrap(), b"abc");
    }

    #[test]
    fn partial_prefix_must_match() {
        let t = tempfile::tempdir().unwrap();
        let root = t.path().join("state");
        let a = t.path().join("a");
        let b = t.path().join("b");
        fs::write(&a, b"abcdef").unwrap();
        fs::write(&b, b"abc").unwrap();
        let c = Control::new("test".into(), true);
        let mut progress = vec![];
        file(
            &root,
            &a,
            &b,
            (&file_identity(&a).unwrap(), 6),
            &file_identity(&b).unwrap(),
            &c,
            |n| progress.push(n),
        )
        .unwrap();
        assert_eq!(progress, [3, 6]);
        assert_eq!(fs::read(&b).unwrap(), b"abcdef");
        fs::write(&a, b"xxxxxx").unwrap();
        assert!(
            file(
                &root,
                &a,
                &b,
                (&file_identity(&a).unwrap(), 6),
                &file_identity(&b).unwrap(),
                &c,
                |_| {}
            )
            .is_err()
        );
    }
}
