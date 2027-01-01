use fileonaut::core::operations::plan_copy;
use std::fs;
use std::io;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_ID: AtomicU64 = AtomicU64::new(0);

struct Fixture(PathBuf);

impl Fixture {
    fn new() -> Self {
        loop {
            let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);

            let path = std::env::temp_dir()
                .join(format!("fileworks-operations-{}-{id}", std::process::id()));

            match fs::create_dir(&path) {
                Ok(()) => return Self(path),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                    continue;
                }
                Err(error) => panic!("{error}"),
            }
        }
    }

    fn write(&self, name: &str, data: &[u8]) -> PathBuf {
        let path = self.0.join(name);
        fs::write(&path, data).unwrap();
        path
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn plans_copy_without_modifying_files() {
    let fixture = Fixture::new();

    let source = fixture.write("source.txt", b"hello");
    let destination = fixture.0.join("copy.txt");

    let plan = plan_copy(&source, &destination).unwrap();

    assert_eq!(plan.source, std::path::absolute(&source).unwrap());

    assert_eq!(plan.destination, std::path::absolute(&destination).unwrap());

    assert_eq!(plan.bytes, 5);
    assert_eq!(fs::read(source).unwrap(), b"hello");
    assert!(!destination.exists());
}

#[test]
fn rejects_existing_destination() {
    let fixture = Fixture::new();

    let source = fixture.write("source.txt", b"abc");
    let destination = fixture.write("copy.txt", b"xyz");

    let error = plan_copy(&source, &destination).unwrap_err();

    assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);

    assert_eq!(fs::read(destination).unwrap(), b"xyz");
}

#[test]
fn rejects_missing_source() {
    let fixture = Fixture::new();

    let error = plan_copy(fixture.0.join("missing.txt"), fixture.0.join("copy.txt")).unwrap_err();

    assert_eq!(error.kind(), io::ErrorKind::NotFound);
}

#[test]
fn rejects_missing_destination_parent() {
    let fixture = Fixture::new();
    let source = fixture.write("source.txt", b"abc");

    let error = plan_copy(source, fixture.0.join("missing/copy.txt")).unwrap_err();

    assert_eq!(error.kind(), io::ErrorKind::NotFound);
}

#[test]
fn rejects_directory_as_source() {
    let fixture = Fixture::new();

    let error = plan_copy(&fixture.0, fixture.0.join("copy")).unwrap_err();

    assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
}

#[test]
fn rejects_copy_to_same_path() {
    let fixture = Fixture::new();
    let source = fixture.write("source.txt", b"abc");

    let error = plan_copy(&source, &source).unwrap_err();

    assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);

    assert_eq!(fs::read(source).unwrap(), b"abc");
}

#[cfg(unix)]
#[test]
fn rejects_symbolic_link_source() {
    use std::os::unix::fs::symlink;

    let fixture = Fixture::new();
    let source = fixture.write("source.txt", b"abc");
    let link = fixture.0.join("link.txt");

    symlink(source, &link).unwrap();

    assert!(plan_copy(link, fixture.0.join("copy.txt")).is_err());
}

#[cfg(unix)]
#[test]
fn rejects_dangling_destination_link() {
    use std::os::unix::fs::symlink;

    let fixture = Fixture::new();
    let source = fixture.write("source.txt", b"abc");
    let destination = fixture.0.join("copy.txt");

    symlink(fixture.0.join("missing.txt"), &destination).unwrap();

    let error = plan_copy(source, destination).unwrap_err();

    assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
}

#[test]
fn copies_and_verifies_file() {
    use fileonaut::core::operations::execute_copy;

    let fixture = Fixture::new();
    let source = fixture.write("source.txt", b"abc");
    let destination = fixture.0.join("copy.txt");

    let plan = plan_copy(&source, &destination).unwrap();
    let result = execute_copy(&plan).unwrap();

    assert_eq!(result.bytes_copied, 3);

    assert_eq!(
        result.hash,
        "6437b3ac38465133ffb63b75273a8db548c558465d79db03fd359c6cd5bd9d85"
    );

    assert_eq!(fs::read(source).unwrap(), b"abc");
    assert_eq!(fs::read(destination).unwrap(), b"abc");
    assert_eq!(fs::read_dir(&fixture.0).unwrap().count(), 2);
}

#[test]
fn copies_empty_file() {
    use fileonaut::core::operations::execute_copy;

    let fixture = Fixture::new();
    let source = fixture.write("empty.txt", b"");
    let destination = fixture.0.join("copy.txt");

    let plan = plan_copy(&source, &destination).unwrap();
    let result = execute_copy(&plan).unwrap();

    assert_eq!(result.bytes_copied, 0);
    assert!(source.exists());
    assert_eq!(fs::metadata(destination).unwrap().len(), 0);
}

#[test]
fn copies_large_file() {
    use fileonaut::core::operations::execute_copy;

    let fixture = Fixture::new();
    let data = vec![42u8; 8 * 1024 * 1024 + 17];

    let source = fixture.write("large.bin", &data);
    let destination = fixture.0.join("copy.bin");

    let plan = plan_copy(&source, &destination).unwrap();
    let result = execute_copy(&plan).unwrap();

    assert_eq!(result.bytes_copied, data.len() as u64);
    assert_eq!(fs::read(source).unwrap(), data);
    assert_eq!(fs::read(destination).unwrap(), data);
}

#[test]
fn rejects_source_size_change_after_planning() {
    use fileonaut::core::operations::execute_copy;

    let fixture = Fixture::new();
    let source = fixture.write("source.txt", b"abc");
    let destination = fixture.0.join("copy.txt");

    let plan = plan_copy(&source, &destination).unwrap();

    fs::write(&source, b"changed content").unwrap();

    assert!(execute_copy(&plan).is_err());
    assert!(!destination.exists());

    assert_eq!(fs::read(source).unwrap(), b"changed content");
}

#[test]
fn preserves_destination_created_after_planning() {
    use fileonaut::core::operations::execute_copy;

    let fixture = Fixture::new();
    let source = fixture.write("source.txt", b"abc");
    let destination = fixture.0.join("copy.txt");

    let plan = plan_copy(&source, &destination).unwrap();

    fs::write(&destination, b"existing content").unwrap();

    let error = execute_copy(&plan).unwrap_err();

    assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);

    assert_eq!(fs::read(source).unwrap(), b"abc");

    assert_eq!(fs::read(destination).unwrap(), b"existing content");
}

#[test]
fn handles_source_removed_after_planning() {
    use fileonaut::core::operations::execute_copy;

    let fixture = Fixture::new();
    let source = fixture.write("source.txt", b"abc");
    let destination = fixture.0.join("copy.txt");

    let plan = plan_copy(&source, &destination).unwrap();

    fs::remove_file(&source).unwrap();

    let error = execute_copy(&plan).unwrap_err();

    assert_eq!(error.kind(), io::ErrorKind::NotFound);
    assert!(!destination.exists());
}

#[test]
fn handles_destination_parent_removed_after_planning() {
    use fileonaut::core::operations::execute_copy;

    let fixture = Fixture::new();
    let source = fixture.write("source.txt", b"abc");

    let folder = fixture.0.join("target");
    fs::create_dir(&folder).unwrap();

    let destination = folder.join("copy.txt");

    let plan = plan_copy(&source, &destination).unwrap();

    fs::remove_dir(&folder).unwrap();

    assert!(execute_copy(&plan).is_err());
    assert!(!destination.exists());
    assert_eq!(fs::read(source).unwrap(), b"abc");
}

#[test]
fn conflict_policy_defaults_to_reject() {
    use fileonaut::core::operations::ConflictPolicy;

    assert_eq!(ConflictPolicy::default(), ConflictPolicy::Reject);
}

#[test]
fn rejects_conflict_with_explicit_policy() {
    use fileonaut::core::operations::{ConflictPolicy, plan_copy_with_policy};

    let fixture = Fixture::new();
    let source = fixture.write("source.txt", b"abc");
    let destination = fixture.write("copy.txt", b"xyz");

    let error = plan_copy_with_policy(&source, &destination, ConflictPolicy::Reject).unwrap_err();

    assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);

    assert_eq!(fs::read(destination).unwrap(), b"xyz");
}

#[test]
fn skips_existing_destination() {
    use fileonaut::core::operations::{ConflictPolicy, CopyDecision, plan_copy_with_policy};

    let fixture = Fixture::new();
    let source = fixture.write("source.txt", b"abc");
    let destination = fixture.write("copy.txt", b"xyz");

    let decision = plan_copy_with_policy(&source, &destination, ConflictPolicy::Skip).unwrap();

    assert_eq!(
        decision,
        CopyDecision::Skipped {
            source: std::path::absolute(&source).unwrap(),
            destination: std::path::absolute(&destination).unwrap(),
        }
    );

    assert_eq!(fs::read(source).unwrap(), b"abc");
    assert_eq!(fs::read(destination).unwrap(), b"xyz");
}

#[test]
fn renames_conflicting_destination() {
    use fileonaut::core::operations::{
        ConflictPolicy, CopyDecision, execute_copy, plan_copy_with_policy,
    };

    let fixture = Fixture::new();
    let source = fixture.write("source.txt", b"abc");
    let destination = fixture.write("copy.txt", b"xyz");

    let decision = plan_copy_with_policy(&source, &destination, ConflictPolicy::Rename).unwrap();

    let CopyDecision::Planned(plan) = decision else {
        panic!("Expected copy plan");
    };

    assert_eq!(plan.destination.file_name().unwrap(), "copy (1).txt");

    assert!(!plan.destination.exists());

    execute_copy(&plan).unwrap();

    assert_eq!(fs::read(destination).unwrap(), b"xyz");
    assert_eq!(fs::read(plan.destination).unwrap(), b"abc");
}

#[test]
fn finds_next_available_number() {
    use fileonaut::core::operations::{ConflictPolicy, CopyDecision, plan_copy_with_policy};

    let fixture = Fixture::new();

    let source = fixture.write("source.txt", b"abc");
    let destination = fixture.write("copy.txt", b"xyz");

    fixture.write("copy (1).txt", b"one");
    fixture.write("copy (2).txt", b"two");

    let decision = plan_copy_with_policy(source, destination, ConflictPolicy::Rename).unwrap();

    let CopyDecision::Planned(plan) = decision else {
        panic!("Expected copy plan");
    };

    assert_eq!(plan.destination.file_name().unwrap(), "copy (3).txt");
}

#[test]
fn renames_file_without_extension() {
    use fileonaut::core::operations::{ConflictPolicy, CopyDecision, plan_copy_with_policy};

    let fixture = Fixture::new();

    let source = fixture.write("source", b"abc");
    let destination = fixture.write("notes", b"xyz");

    let decision = plan_copy_with_policy(source, destination, ConflictPolicy::Rename).unwrap();

    let CopyDecision::Planned(plan) = decision else {
        panic!("Expected copy plan");
    };

    assert_eq!(plan.destination.file_name().unwrap(), "notes (1)");
}

#[test]
fn preserves_unicode_destination_name() {
    use fileonaut::core::operations::{ConflictPolicy, CopyDecision, plan_copy_with_policy};

    let fixture = Fixture::new();

    let source = fixture.write("source.txt", b"abc");
    let destination = fixture.write("Ölçüm.txt", b"xyz");

    let decision = plan_copy_with_policy(source, destination, ConflictPolicy::Rename).unwrap();

    let CopyDecision::Planned(plan) = decision else {
        panic!("Expected copy plan");
    };

    assert_eq!(plan.destination.file_name().unwrap(), "Ölçüm (1).txt");
}

#[test]
fn keeps_original_name_without_conflict() {
    use fileonaut::core::operations::{ConflictPolicy, CopyDecision, plan_copy_with_policy};

    let fixture = Fixture::new();

    let source = fixture.write("source.txt", b"abc");
    let destination = fixture.0.join("copy.txt");

    for policy in [
        ConflictPolicy::Reject,
        ConflictPolicy::Skip,
        ConflictPolicy::Rename,
    ] {
        let decision = plan_copy_with_policy(&source, &destination, policy).unwrap();

        let CopyDecision::Planned(plan) = decision else {
            panic!("Expected copy plan");
        };

        assert_eq!(plan.destination, std::path::absolute(&destination).unwrap());

        assert!(!destination.exists());
    }
}

#[test]
fn skip_policy_does_not_hide_missing_source() {
    use fileonaut::core::operations::{ConflictPolicy, plan_copy_with_policy};

    let fixture = Fixture::new();
    let destination = fixture.write("copy.txt", b"xyz");

    let error = plan_copy_with_policy(
        fixture.0.join("missing.txt"),
        &destination,
        ConflictPolicy::Skip,
    )
    .unwrap_err();

    assert_eq!(error.kind(), io::ErrorKind::NotFound);
    assert_eq!(fs::read(destination).unwrap(), b"xyz");
}

#[test]
fn renamed_destination_is_not_overwritten_if_created_later() {
    use fileonaut::core::operations::{
        ConflictPolicy, CopyDecision, execute_copy, plan_copy_with_policy,
    };

    let fixture = Fixture::new();
    let source = fixture.write("source.txt", b"abc");
    let destination = fixture.write("copy.txt", b"xyz");

    let decision = plan_copy_with_policy(&source, &destination, ConflictPolicy::Rename).unwrap();

    let CopyDecision::Planned(plan) = decision else {
        panic!("Expected copy plan");
    };

    fs::write(&plan.destination, b"new content").unwrap();

    let error = execute_copy(&plan).unwrap_err();

    assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);

    assert_eq!(fs::read(source).unwrap(), b"abc");
    assert_eq!(fs::read(destination).unwrap(), b"xyz");
    assert_eq!(fs::read(plan.destination).unwrap(), b"new content");
}

#[test]
fn move_planning_is_read_only() {
    use fileonaut::core::moving::{MoveDecision, plan_move};
    use fileonaut::core::operations::ConflictPolicy;

    let fixture = Fixture::new();
    let source = fixture.write("source.txt", b"abc");
    let destination = fixture.0.join("moved.txt");

    let decision = plan_move(&source, &destination, ConflictPolicy::Reject).unwrap();

    let MoveDecision::Planned(plan) = decision else {
        panic!("Expected move plan");
    };

    assert_eq!(plan.bytes(), 3);
    assert!(source.exists());
    assert!(!destination.exists());
}

#[test]
fn moves_file_without_changing_content() {
    use fileonaut::core::moving::{MoveDecision, execute_move, plan_move};
    use fileonaut::core::operations::ConflictPolicy;

    let fixture = Fixture::new();
    let source = fixture.write("source.txt", b"abc");
    let destination = fixture.0.join("moved.txt");

    let MoveDecision::Planned(plan) =
        plan_move(&source, &destination, ConflictPolicy::Reject).unwrap()
    else {
        panic!("Expected move plan");
    };

    let result = execute_move(&plan).unwrap();

    assert_eq!(result.bytes_moved, 3);
    assert!(!source.exists());
    assert_eq!(fs::read(destination).unwrap(), b"abc");
}

#[test]
fn moves_file_between_directories() {
    use fileonaut::core::moving::{MoveDecision, execute_move, plan_move};
    use fileonaut::core::operations::ConflictPolicy;

    let fixture = Fixture::new();
    let source = fixture.write("source.txt", b"abc");

    let folder = fixture.0.join("target");
    fs::create_dir(&folder).unwrap();

    let destination = folder.join("source.txt");

    let MoveDecision::Planned(plan) =
        plan_move(&source, &destination, ConflictPolicy::Reject).unwrap()
    else {
        panic!("Expected move plan");
    };

    execute_move(&plan).unwrap();

    assert!(!source.exists());
    assert_eq!(fs::read(destination).unwrap(), b"abc");
}

#[test]
fn move_preserves_existing_destination() {
    use fileonaut::core::moving::plan_move;
    use fileonaut::core::operations::ConflictPolicy;

    let fixture = Fixture::new();
    let source = fixture.write("source.txt", b"abc");
    let destination = fixture.write("moved.txt", b"xyz");

    let error = plan_move(&source, &destination, ConflictPolicy::Reject).unwrap_err();

    assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
    assert_eq!(fs::read(source).unwrap(), b"abc");
    assert_eq!(fs::read(destination).unwrap(), b"xyz");
}

#[test]
fn move_supports_skip_policy() {
    use fileonaut::core::moving::{MoveDecision, plan_move};
    use fileonaut::core::operations::ConflictPolicy;

    let fixture = Fixture::new();
    let source = fixture.write("source.txt", b"abc");
    let destination = fixture.write("moved.txt", b"xyz");

    let decision = plan_move(&source, &destination, ConflictPolicy::Skip).unwrap();

    assert!(matches!(decision, MoveDecision::Skipped { .. }));

    assert_eq!(fs::read(source).unwrap(), b"abc");
    assert_eq!(fs::read(destination).unwrap(), b"xyz");
}

#[test]
fn move_supports_rename_policy() {
    use fileonaut::core::moving::{MoveDecision, execute_move, plan_move};
    use fileonaut::core::operations::ConflictPolicy;

    let fixture = Fixture::new();
    let source = fixture.write("source.txt", b"abc");
    let destination = fixture.write("moved.txt", b"xyz");

    let MoveDecision::Planned(plan) =
        plan_move(&source, &destination, ConflictPolicy::Rename).unwrap()
    else {
        panic!("Expected move plan");
    };

    assert_eq!(plan.destination().file_name().unwrap(), "moved (1).txt");

    execute_move(&plan).unwrap();

    assert!(!source.exists());
    assert_eq!(fs::read(destination).unwrap(), b"xyz");
    assert_eq!(fs::read(plan.destination()).unwrap(), b"abc");
}

#[test]
fn move_rejects_destination_created_after_planning() {
    use fileonaut::core::moving::{MoveDecision, execute_move, plan_move};
    use fileonaut::core::operations::ConflictPolicy;

    let fixture = Fixture::new();
    let source = fixture.write("source.txt", b"abc");
    let destination = fixture.0.join("moved.txt");

    let MoveDecision::Planned(plan) =
        plan_move(&source, &destination, ConflictPolicy::Reject).unwrap()
    else {
        panic!("Expected move plan");
    };

    fs::write(&destination, b"existing").unwrap();

    assert!(execute_move(&plan).is_err());
    assert_eq!(fs::read(source).unwrap(), b"abc");
    assert_eq!(fs::read(destination).unwrap(), b"existing");
}

#[test]
fn move_rejects_changed_source_size() {
    use fileonaut::core::moving::{MoveDecision, execute_move, plan_move};
    use fileonaut::core::operations::ConflictPolicy;

    let fixture = Fixture::new();
    let source = fixture.write("source.txt", b"abc");
    let destination = fixture.0.join("moved.txt");

    let MoveDecision::Planned(plan) =
        plan_move(&source, &destination, ConflictPolicy::Reject).unwrap()
    else {
        panic!("Expected move plan");
    };

    fs::write(&source, b"modified content").unwrap();

    assert!(execute_move(&plan).is_err());
    assert!(source.exists());
    assert!(!destination.exists());
}

#[test]
fn move_supports_unicode_names() {
    use fileonaut::core::moving::{MoveDecision, execute_move, plan_move};
    use fileonaut::core::operations::ConflictPolicy;

    let fixture = Fixture::new();
    let source = fixture.write("Ölçüm.txt", b"abc");
    let destination = fixture.0.join("Ölçüm sonuçları.txt");

    let MoveDecision::Planned(plan) =
        plan_move(&source, &destination, ConflictPolicy::Reject).unwrap()
    else {
        panic!("Expected move plan");
    };

    execute_move(&plan).unwrap();

    assert!(!source.exists());
    assert_eq!(fs::read(destination).unwrap(), b"abc");
}

#[test]
fn move_preserves_modified_timestamp() {
    use fileonaut::core::moving::{MoveDecision, execute_move, plan_move};
    use fileonaut::core::operations::ConflictPolicy;

    let fixture = Fixture::new();
    let source = fixture.write("source.txt", b"abc");
    let destination = fixture.0.join("moved.txt");

    let modified = fs::metadata(&source).unwrap().modified().unwrap();

    let MoveDecision::Planned(plan) =
        plan_move(&source, &destination, ConflictPolicy::Reject).unwrap()
    else {
        panic!("Expected move plan");
    };

    execute_move(&plan).unwrap();

    assert_eq!(
        fs::metadata(destination).unwrap().modified().unwrap(),
        modified
    );
}

#[test]
fn staged_move_preserves_original_file() {
    use fileonaut::core::moving::{MoveDecision, plan_move, stage_cross_volume_move};
    use fileonaut::core::operations::ConflictPolicy;

    let fixture = Fixture::new();
    let source = fixture.write("source.txt", b"abc");
    let destination = fixture.0.join("target.txt");

    let MoveDecision::Planned(plan) =
        plan_move(&source, &destination, ConflictPolicy::Reject).unwrap()
    else {
        panic!("Expected move plan");
    };

    let result = stage_cross_volume_move(&plan).unwrap();

    assert_eq!(result.bytes_copied, 3);

    assert_eq!(
        result.hash,
        "6437b3ac38465133ffb63b75273a8db548c558465d79db03fd359c6cd5bd9d85"
    );

    assert_eq!(fs::read(source).unwrap(), b"abc");
    assert_eq!(fs::read(destination).unwrap(), b"abc");
}

#[test]
fn staged_move_supports_empty_files() {
    use fileonaut::core::moving::{MoveDecision, plan_move, stage_cross_volume_move};
    use fileonaut::core::operations::ConflictPolicy;

    let fixture = Fixture::new();
    let source = fixture.write("empty.txt", b"");
    let destination = fixture.0.join("target.txt");

    let MoveDecision::Planned(plan) =
        plan_move(&source, &destination, ConflictPolicy::Reject).unwrap()
    else {
        panic!("Expected move plan");
    };

    let result = stage_cross_volume_move(&plan).unwrap();

    assert_eq!(result.bytes_copied, 0);
    assert!(source.exists());
    assert_eq!(fs::metadata(destination).unwrap().len(), 0);
}

#[test]
fn staged_move_preserves_conflicting_destination() {
    use fileonaut::core::moving::{MoveDecision, plan_move, stage_cross_volume_move};
    use fileonaut::core::operations::ConflictPolicy;

    let fixture = Fixture::new();
    let source = fixture.write("source.txt", b"abc");
    let destination = fixture.0.join("target.txt");

    let MoveDecision::Planned(plan) =
        plan_move(&source, &destination, ConflictPolicy::Reject).unwrap()
    else {
        panic!("Expected move plan");
    };

    fs::write(&destination, b"existing").unwrap();

    assert!(stage_cross_volume_move(&plan).is_err());

    assert_eq!(fs::read(source).unwrap(), b"abc");
    assert_eq!(fs::read(destination).unwrap(), b"existing");
}

#[test]
fn staged_move_rejects_changed_source_size() {
    use fileonaut::core::moving::{MoveDecision, plan_move, stage_cross_volume_move};
    use fileonaut::core::operations::ConflictPolicy;

    let fixture = Fixture::new();
    let source = fixture.write("source.txt", b"abc");
    let destination = fixture.0.join("target.txt");

    let MoveDecision::Planned(plan) =
        plan_move(&source, &destination, ConflictPolicy::Reject).unwrap()
    else {
        panic!("Expected move plan");
    };

    fs::write(&source, b"modified content").unwrap();

    assert!(stage_cross_volume_move(&plan).is_err());
    assert!(!destination.exists());

    assert_eq!(fs::read(source).unwrap(), b"modified content");
}

#[test]
fn move_fallback_prefers_native_move() {
    use fileonaut::core::moving::{
        MoveDecision, MoveOutcome, execute_move_with_fallback, plan_move,
    };
    use fileonaut::core::operations::ConflictPolicy;

    let fixture = Fixture::new();
    let source = fixture.write("source.txt", b"abc");
    let destination = fixture.0.join("target.txt");

    let MoveDecision::Planned(plan) =
        plan_move(&source, &destination, ConflictPolicy::Reject).unwrap()
    else {
        panic!("Expected move plan");
    };

    let result = execute_move_with_fallback(&plan).unwrap();

    assert!(matches!(result, MoveOutcome::Moved(_)));
    assert!(!source.exists());
    assert_eq!(fs::read(destination).unwrap(), b"abc");
}

#[test]
fn move_fallback_does_not_ignore_conflicts() {
    use fileonaut::core::moving::{MoveDecision, execute_move_with_fallback, plan_move};
    use fileonaut::core::operations::ConflictPolicy;

    let fixture = Fixture::new();
    let source = fixture.write("source.txt", b"abc");
    let destination = fixture.0.join("target.txt");

    let MoveDecision::Planned(plan) =
        plan_move(&source, &destination, ConflictPolicy::Reject).unwrap()
    else {
        panic!("Expected move plan");
    };

    fs::write(&destination, b"existing").unwrap();

    let error = execute_move_with_fallback(&plan).unwrap_err();

    assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
    assert_eq!(fs::read(source).unwrap(), b"abc");
    assert_eq!(fs::read(destination).unwrap(), b"existing");
}

#[test]
fn batch_planning_is_read_only() {
    use fileonaut::core::batch::plan_batch_copy;

    let fixture = Fixture::new();

    let first = fixture.write("a.txt", b"abc");
    let second = fixture.write("b.txt", b"hello");

    let target = fixture.0.join("target");
    fs::create_dir(&target).unwrap();

    let plan = plan_batch_copy(&[first, second], &target).unwrap();

    assert_eq!(plan.file_count(), 2);
    assert_eq!(plan.total_bytes(), 8);
    assert_eq!(fs::read_dir(target).unwrap().count(), 0);
}

#[test]
fn copies_multiple_files() {
    use fileonaut::core::batch::{execute_batch, plan_batch_copy};

    let fixture = Fixture::new();

    let first = fixture.write("a.txt", b"abc");
    let second = fixture.write("b.txt", b"hello");

    let target = fixture.0.join("target");
    fs::create_dir(&target).unwrap();

    let plan = plan_batch_copy(&[first.clone(), second.clone()], &target).unwrap();

    let report = execute_batch(&plan);

    assert!(report.completed());
    assert_eq!(report.copied_files.len(), 2);
    assert_eq!(report.bytes_copied(), 8);

    assert_eq!(fs::read(first).unwrap(), b"abc");
    assert_eq!(fs::read(second).unwrap(), b"hello");

    assert_eq!(fs::read(target.join("a.txt")).unwrap(), b"abc");

    assert_eq!(fs::read(target.join("b.txt")).unwrap(), b"hello");
}

#[test]
fn copies_nested_directory_tree() {
    use fileonaut::core::batch::{execute_batch, plan_directory_copy};

    let fixture = Fixture::new();

    let source = fixture.0.join("source");
    let target = fixture.0.join("target");

    fs::create_dir_all(source.join("nested/deep")).unwrap();

    fs::write(source.join("first.txt"), b"abc").unwrap();

    fs::write(source.join("nested/deep/second.txt"), b"hello").unwrap();

    let plan = plan_directory_copy(&source, &target).unwrap();

    assert_eq!(plan.file_count(), 2);
    assert_eq!(plan.directory_count(), 3);
    assert_eq!(plan.total_bytes(), 8);
    assert!(!target.exists());

    let report = execute_batch(&plan);

    assert!(report.completed());
    assert_eq!(report.created_directories.len(), 3);

    assert_eq!(fs::read(target.join("first.txt")).unwrap(), b"abc");

    assert_eq!(
        fs::read(target.join("nested/deep/second.txt")).unwrap(),
        b"hello"
    );

    assert!(source.exists());
}

#[test]
fn preserves_empty_directories() {
    use fileonaut::core::batch::{execute_batch, plan_directory_copy};

    let fixture = Fixture::new();

    let source = fixture.0.join("source");
    let target = fixture.0.join("target");

    fs::create_dir_all(source.join("empty/nested")).unwrap();

    let plan = plan_directory_copy(&source, &target).unwrap();

    assert_eq!(plan.file_count(), 0);
    assert_eq!(plan.directory_count(), 3);

    let report = execute_batch(&plan);

    assert!(report.completed());
    assert!(target.join("empty/nested").is_dir());
}

#[test]
fn rejects_directory_copy_into_itself() {
    use fileonaut::core::batch::plan_directory_copy;

    let fixture = Fixture::new();

    let source = fixture.0.join("source");
    fs::create_dir(&source).unwrap();

    let target = source.join("copy");

    let error = plan_directory_copy(&source, &target).unwrap_err();

    assert_eq!(error.kind(), io::ErrorKind::InvalidInput);

    assert!(!target.exists());
}

#[test]
fn rejects_existing_directory_destination() {
    use fileonaut::core::batch::plan_directory_copy;

    let fixture = Fixture::new();

    let source = fixture.0.join("source");
    let target = fixture.0.join("target");

    fs::create_dir(&source).unwrap();
    fs::create_dir(&target).unwrap();

    let error = plan_directory_copy(source, target).unwrap_err();

    assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
}

#[test]
fn rejects_empty_batch() {
    use fileonaut::core::batch::plan_batch_copy;

    let fixture = Fixture::new();

    let error = plan_batch_copy(&[], &fixture.0).unwrap_err();

    assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
}

#[test]
fn rejects_duplicate_batch_destinations() {
    use fileonaut::core::batch::plan_batch_copy;

    let fixture = Fixture::new();

    let source = fixture.write("source.txt", b"abc");
    let target = fixture.0.join("target");

    fs::create_dir(&target).unwrap();

    let error = plan_batch_copy(&[source.clone(), source], &target).unwrap_err();

    assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);

    assert_eq!(fs::read_dir(target).unwrap().count(), 0);
}

#[test]
fn reports_partial_batch_without_data_loss() {
    use fileonaut::core::batch::{execute_batch, plan_batch_copy};

    let fixture = Fixture::new();

    let first = fixture.write("a.txt", b"abc");
    let second = fixture.write("b.txt", b"hello");
    let third = fixture.write("c.txt", b"xyz");

    let target = fixture.0.join("target");
    fs::create_dir(&target).unwrap();

    let plan = plan_batch_copy(&[first.clone(), second.clone(), third.clone()], &target).unwrap();

    fs::write(target.join("b.txt"), b"existing").unwrap();

    let report = execute_batch(&plan);

    assert!(!report.completed());
    assert_eq!(report.copied_files.len(), 1);

    assert_eq!(
        report.failure.unwrap().error.kind(),
        io::ErrorKind::AlreadyExists
    );

    assert_eq!(fs::read(target.join("a.txt")).unwrap(), b"abc");

    assert_eq!(fs::read(target.join("b.txt")).unwrap(), b"existing");

    assert!(!target.join("c.txt").exists());

    assert!(first.exists());
    assert!(second.exists());
    assert!(third.exists());
}

#[cfg(unix)]
#[test]
fn rejects_symbolic_links_in_directory_tree() {
    use fileonaut::core::batch::plan_directory_copy;
    use std::os::unix::fs::symlink;

    let fixture = Fixture::new();

    let source = fixture.0.join("source");
    let target = fixture.0.join("target");

    fs::create_dir(&source).unwrap();

    let original = fixture.write("original.txt", b"abc");

    symlink(original, source.join("link.txt")).unwrap();

    assert!(plan_directory_copy(source, &target).is_err());

    assert!(!target.exists());
}

#[test]
fn reports_copy_progress_in_order() {
    use fileonaut::core::operations::{CopyPhase, execute_copy_with_progress};
    use std::sync::atomic::AtomicBool;

    let fixture = Fixture::new();
    let data = vec![42u8; 1024 * 1024];

    let source = fixture.write("source.bin", &data);
    let destination = fixture.0.join("copy.bin");

    let plan = plan_copy(&source, &destination).unwrap();
    let cancel = AtomicBool::new(false);
    let mut events = Vec::new();

    execute_copy_with_progress(&plan, &cancel, |event| events.push(event)).unwrap();

    assert_eq!(events.first().unwrap().phase, CopyPhase::Copying);

    assert_eq!(events.first().unwrap().bytes_copied, 0);

    assert_eq!(events.last().unwrap().phase, CopyPhase::Completed);

    assert_eq!(events.last().unwrap().bytes_copied, data.len() as u64);

    assert!(
        events
            .windows(2)
            .all(|pair| { pair[0].bytes_copied <= pair[1].bytes_copied })
    );

    assert!(
        events
            .iter()
            .any(|event| { event.phase == CopyPhase::Verifying })
    );

    assert!(
        events
            .iter()
            .any(|event| { event.phase == CopyPhase::Publishing })
    );
}

#[test]
fn reports_valid_progress_for_empty_file() {
    use fileonaut::core::operations::{CopyPhase, execute_copy_with_progress};
    use std::sync::atomic::AtomicBool;

    let fixture = Fixture::new();

    let source = fixture.write("empty.txt", b"");
    let destination = fixture.0.join("copy.txt");

    let plan = plan_copy(source, destination).unwrap();

    let cancel = AtomicBool::new(false);
    let mut events = Vec::new();

    execute_copy_with_progress(&plan, &cancel, |event| events.push(event)).unwrap();

    assert_eq!(events.last().unwrap().phase, CopyPhase::Completed);

    assert_eq!(events.last().unwrap().percentage(), 100.0);
}

#[test]
fn cancels_before_copy_begins() {
    use fileonaut::core::operations::{CopyCancelled, execute_copy_with_progress};
    use std::sync::atomic::AtomicBool;

    let fixture = Fixture::new();

    let source = fixture.write("source.txt", b"abc");
    let destination = fixture.0.join("copy.txt");

    let plan = plan_copy(&source, &destination).unwrap();

    let cancel = AtomicBool::new(true);

    let error = execute_copy_with_progress(&plan, &cancel, |_| {}).unwrap_err();

    assert!(error.get_ref().unwrap().is::<CopyCancelled>());

    assert_eq!(fs::read(source).unwrap(), b"abc");
    assert!(!destination.exists());
    assert_eq!(fs::read_dir(&fixture.0).unwrap().count(), 1);
}

#[test]
fn cancellation_removes_partial_copy() {
    use fileonaut::core::operations::{CopyPhase, execute_copy_with_progress};
    use std::sync::atomic::{AtomicBool, Ordering};

    let fixture = Fixture::new();
    let data = vec![42u8; 1024 * 1024];

    let source = fixture.write("source.bin", &data);
    let destination = fixture.0.join("copy.bin");

    let plan = plan_copy(&source, &destination).unwrap();

    let cancel = AtomicBool::new(false);

    let result = execute_copy_with_progress(&plan, &cancel, |event| {
        if event.phase == CopyPhase::Copying && event.bytes_copied > 0 {
            cancel.store(true, Ordering::Relaxed);
        }
    });

    assert!(result.is_err());
    assert!(!destination.exists());
    assert_eq!(fs::read(source).unwrap(), data);
    assert_eq!(fs::read_dir(&fixture.0).unwrap().count(), 1);
}

#[test]
fn cancels_before_verification() {
    use fileonaut::core::operations::{CopyPhase, execute_copy_with_progress};
    use std::sync::atomic::{AtomicBool, Ordering};

    let fixture = Fixture::new();

    let source = fixture.write("source.txt", b"abc");
    let destination = fixture.0.join("copy.txt");

    let plan = plan_copy(&source, &destination).unwrap();

    let cancel = AtomicBool::new(false);

    let result = execute_copy_with_progress(&plan, &cancel, |event| {
        if event.phase == CopyPhase::Verifying {
            cancel.store(true, Ordering::Relaxed);
        }
    });

    assert!(result.is_err());
    assert!(!destination.exists());
    assert_eq!(fs::read(source).unwrap(), b"abc");
    assert_eq!(fs::read_dir(&fixture.0).unwrap().count(), 1);
}

#[test]
fn cancels_before_destination_publication() {
    use fileonaut::core::operations::{CopyPhase, execute_copy_with_progress};
    use std::sync::atomic::{AtomicBool, Ordering};

    let fixture = Fixture::new();

    let source = fixture.write("source.txt", b"abc");
    let destination = fixture.0.join("copy.txt");

    let plan = plan_copy(&source, &destination).unwrap();

    let cancel = AtomicBool::new(false);

    let result = execute_copy_with_progress(&plan, &cancel, |event| {
        if event.phase == CopyPhase::Publishing {
            cancel.store(true, Ordering::Relaxed);
        }
    });

    assert!(result.is_err());
    assert!(!destination.exists());
    assert_eq!(fs::read(source).unwrap(), b"abc");
    assert_eq!(fs::read_dir(&fixture.0).unwrap().count(), 1);
}

#[test]
fn completed_copy_is_not_deleted_by_late_cancellation() {
    use fileonaut::core::operations::{CopyPhase, execute_copy_with_progress};
    use std::sync::atomic::{AtomicBool, Ordering};

    let fixture = Fixture::new();

    let source = fixture.write("source.txt", b"abc");
    let destination = fixture.0.join("copy.txt");

    let plan = plan_copy(&source, &destination).unwrap();

    let cancel = AtomicBool::new(false);

    let result = execute_copy_with_progress(&plan, &cancel, |event| {
        if event.phase == CopyPhase::Completed {
            cancel.store(true, Ordering::Relaxed);
        }
    });

    assert!(result.is_ok());
    assert_eq!(fs::read(source).unwrap(), b"abc");
    assert_eq!(fs::read(destination).unwrap(), b"abc");
}

#[test]
fn reports_aggregate_batch_progress() {
    use fileonaut::core::batch::{BatchPhase, execute_batch_with_progress, plan_batch_copy};
    use std::sync::atomic::AtomicBool;

    let fixture = Fixture::new();

    let first = fixture.write("a.txt", b"abc");
    let second = fixture.write("b.txt", b"hello");

    let target = fixture.0.join("target");
    fs::create_dir(&target).unwrap();

    let plan = plan_batch_copy(&[first, second], &target).unwrap();

    let cancel = AtomicBool::new(false);
    let mut events = Vec::new();

    let report = execute_batch_with_progress(&plan, &cancel, |event| events.push(event));

    assert!(report.completed());
    assert!(!report.cancelled());

    let last = events.last().unwrap();

    assert_eq!(last.phase, BatchPhase::Completed);
    assert_eq!(last.completed_files, 2);
    assert_eq!(last.total_files, 2);
    assert_eq!(last.bytes_copied, 8);
    assert_eq!(last.total_bytes, 8);
    assert_eq!(last.percentage(), 100.0);

    assert!(
        events
            .windows(2)
            .all(|pair| { pair[0].bytes_copied <= pair[1].bytes_copied })
    );

    assert!(
        events
            .iter()
            .all(|event| { event.bytes_per_second.is_finite() })
    );
}

#[test]
fn cancels_batch_before_first_file() {
    use fileonaut::core::batch::{execute_batch_with_progress, plan_batch_copy};
    use std::sync::atomic::AtomicBool;

    let fixture = Fixture::new();

    let source = fixture.write("a.txt", b"abc");

    let target = fixture.0.join("target");
    fs::create_dir(&target).unwrap();

    let plan = plan_batch_copy(std::slice::from_ref(&source), &target).unwrap();

    let cancel = AtomicBool::new(true);

    let report = execute_batch_with_progress(&plan, &cancel, |_| {});

    assert!(report.cancelled());
    assert!(!report.completed());
    assert!(report.copied_files.is_empty());

    assert_eq!(fs::read(source).unwrap(), b"abc");
    assert_eq!(fs::read_dir(target).unwrap().count(), 0);
}

#[test]
fn cancels_batch_between_files() {
    use fileonaut::core::batch::{BatchPhase, execute_batch_with_progress, plan_batch_copy};
    use fileonaut::core::operations::CopyPhase;
    use std::sync::atomic::{AtomicBool, Ordering};

    let fixture = Fixture::new();

    let first = fixture.write("a.txt", b"abc");
    let second = fixture.write("b.txt", b"hello");

    let target = fixture.0.join("target");
    fs::create_dir(&target).unwrap();

    let plan = plan_batch_copy(&[first.clone(), second.clone()], &target).unwrap();

    let cancel = AtomicBool::new(false);

    let report = execute_batch_with_progress(&plan, &cancel, |event| {
        if event.phase == BatchPhase::File(CopyPhase::Completed) {
            cancel.store(true, Ordering::Relaxed);
        }
    });

    assert!(report.cancelled());
    assert!(!report.completed());
    assert_eq!(report.copied_files.len(), 1);

    assert_eq!(fs::read(target.join("a.txt")).unwrap(), b"abc");

    assert!(!target.join("b.txt").exists());

    assert!(first.exists());
    assert!(second.exists());
}

#[test]
fn cancels_during_batch_file_copy() {
    use fileonaut::core::batch::{BatchPhase, execute_batch_with_progress, plan_batch_copy};
    use fileonaut::core::operations::CopyPhase;
    use std::sync::atomic::{AtomicBool, Ordering};

    let fixture = Fixture::new();

    let data = vec![42u8; 1024 * 1024];
    let source = fixture.write("large.bin", &data);

    let target = fixture.0.join("target");
    fs::create_dir(&target).unwrap();

    let plan = plan_batch_copy(std::slice::from_ref(&source), &target).unwrap();

    let cancel = AtomicBool::new(false);

    let report = execute_batch_with_progress(&plan, &cancel, |event| {
        if event.phase == BatchPhase::File(CopyPhase::Copying) && event.bytes_copied > 0 {
            cancel.store(true, Ordering::Relaxed);
        }
    });

    assert!(report.cancelled());
    assert!(report.copied_files.is_empty());
    assert_eq!(fs::read(source).unwrap(), data);

    assert_eq!(fs::read_dir(target).unwrap().count(), 0);
}

#[test]
fn cancels_before_directory_creation() {
    use fileonaut::core::batch::{execute_batch_with_progress, plan_directory_copy};
    use std::sync::atomic::AtomicBool;

    let fixture = Fixture::new();

    let source = fixture.0.join("source");
    let target = fixture.0.join("target");

    fs::create_dir_all(source.join("nested")).unwrap();

    let plan = plan_directory_copy(&source, &target).unwrap();

    let cancel = AtomicBool::new(true);

    let report = execute_batch_with_progress(&plan, &cancel, |_| {});

    assert!(report.cancelled());
    assert!(report.created_directories.is_empty());
    assert!(source.join("nested").is_dir());
    assert!(!target.exists());
}

#[test]
fn reports_completion_for_empty_directory_tree() {
    use fileonaut::core::batch::{BatchPhase, execute_batch_with_progress, plan_directory_copy};
    use std::sync::atomic::AtomicBool;

    let fixture = Fixture::new();

    let source = fixture.0.join("source");
    let target = fixture.0.join("target");

    fs::create_dir_all(source.join("nested")).unwrap();

    let plan = plan_directory_copy(&source, &target).unwrap();

    let cancel = AtomicBool::new(false);
    let mut events = Vec::new();

    let report = execute_batch_with_progress(&plan, &cancel, |event| events.push(event));

    assert!(report.completed());

    let last = events.last().unwrap();

    assert_eq!(last.phase, BatchPhase::Completed);
    assert_eq!(last.created_directories, 2);
    assert_eq!(last.total_directories, 2);
    assert_eq!(last.total_bytes, 0);
    assert_eq!(last.percentage(), 100.0);
    assert!(target.join("nested").is_dir());
}

#[test]
fn rejects_same_size_replacement_after_copy_planning() {
    use fileonaut::core::operations::execute_copy;

    let fixture = Fixture::new();
    let source = fixture.write("source.txt", b"abc");
    let destination = fixture.0.join("copy.txt");
    let original = fixture.0.join("original.txt");

    let plan = plan_copy(&source, &destination).unwrap();

    fs::rename(&source, &original).unwrap();
    fs::write(&source, b"xyz").unwrap();

    assert!(execute_copy(&plan).is_err());
    assert!(!destination.exists());
    assert_eq!(fs::read(&source).unwrap(), b"xyz");
    assert_eq!(fs::read(&original).unwrap(), b"abc");
}
