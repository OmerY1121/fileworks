use fileonaut::{
    core::{
        journal::{Journal, OperationKind},
        storage::ScanCancellation,
    },
    modules::fileflow::{
        Action, Workflow, WorkflowError,
        preview::preview_workflow,
        records::{DefinitionKind, HistoryEntry, HistoryOutcome, LocalStore, Recorder},
        safety::{ApprovalInbox, MAX_APPROVED_COPY_BYTES, inspect_interrupted_copy},
    },
};
use std::{fs, io, path::Path, sync::atomic::AtomicBool};

fn copy(destination: &str) -> Action {
    Action::Copy {
        destination: destination.into(),
    }
}

fn definition() -> Workflow {
    let mut recorder = Recorder::new("Safe copy".into());
    recorder.record(copy("result.txt")).unwrap();
    recorder.finish().unwrap()
}

#[test]
fn recorder_edits_transactionally_and_replays_through_preview() {
    let fixture = tempfile::tempdir().unwrap();
    let root = fixture.path();
    fs::write(root.join("source.txt"), "data").unwrap();
    let mut recorder = Recorder::new("Recorded".into());
    recorder.record(copy("result.txt")).unwrap();
    assert!(recorder.record(copy("../outside.txt")).is_err());
    assert!(recorder.replace(0, copy("../outside.txt")).is_err());
    recorder.record(Action::Hash {}).unwrap();
    assert_eq!(recorder.remove(1).unwrap(), Action::Hash {});
    let workflow = recorder.finish().unwrap();
    assert_eq!(workflow.actions, [copy("result.txt")]);
    let report =
        preview_workflow(&workflow, root, "source.txt", root, ScanCancellation::new()).unwrap();
    assert_eq!(report.destination_payload_bytes(), 4);
    assert!(!root.join("result.txt").exists());
}

#[test]
fn local_records_round_trip_without_overwriting_or_allowing_traversal() {
    let fixture = tempfile::tempdir().unwrap();
    let store = LocalStore::create(&fixture.path().join("fileflow")).unwrap();
    let workflow = definition();
    store
        .save(DefinitionKind::Workflow, "report", &workflow)
        .unwrap();
    store
        .save(DefinitionKind::Template, "report", &workflow)
        .unwrap();
    assert_eq!(
        store.load(DefinitionKind::Workflow, "report").unwrap(),
        workflow
    );
    assert_eq!(
        store.load(DefinitionKind::Template, "report").unwrap(),
        workflow
    );
    assert!(
        matches!(store.save(DefinitionKind::Workflow, "report", &workflow),
        Err(WorkflowError::Io(error)) if error.kind() == io::ErrorKind::AlreadyExists)
    );
    assert!(
        store
            .save(DefinitionKind::Workflow, "../escape", &workflow)
            .is_err()
    );
    let entry = HistoryEntry {
        unix_seconds: 5,
        actions: 1,
        outcome: HistoryOutcome::Previewed,
    };
    store.save_history("run-1", entry).unwrap();
    assert_eq!(store.load_history("run-1").unwrap(), entry);
    assert!(store.save_history("run-1", entry).is_err());
}

#[test]
fn store_refuses_a_replaced_root() {
    let fixture = tempfile::tempdir().unwrap();
    let root = fixture.path().join("fileflow");
    let store = LocalStore::create(&root).unwrap();
    fs::rename(&root, fixture.path().join("old-fileflow")).unwrap();
    fs::create_dir(&root).unwrap();
    assert!(
        store
            .save(DefinitionKind::Workflow, "report", &definition())
            .is_err()
    );
    assert!(!root.join("workflow-report.json").exists());
}

fn setup(
    root: &Path,
) -> (
    Journal,
    fileonaut::modules::fileflow::preview::WorkflowPreview,
) {
    fs::write(root.join("source.txt"), "data").unwrap();
    let journal = Journal::open(root.join("journal")).unwrap();
    let report = preview_workflow(
        &definition(),
        root,
        "source.txt",
        root,
        ScanCancellation::new(),
    )
    .unwrap();
    (journal, report)
}

#[test]
fn copy_requires_current_one_time_approval_and_recovers_via_existing_journal() {
    let fixture = tempfile::tempdir().unwrap();
    let root = fixture.path();
    let (journal, report) = setup(root);
    let mut inbox = ApprovalInbox::default();
    assert!(inbox.submit_copy(&report, 3).is_err());
    let rejected = inbox.submit_copy(&report, 4).unwrap();
    inbox.reject(rejected).unwrap();
    assert!(inbox.approve(rejected).is_err());
    assert!(!root.join("result.txt").exists());

    let approved = inbox.submit_copy(&report, 4).unwrap();
    assert!(inbox.approve(rejected).is_err());
    let (_, hash) = inbox.review(approved).unwrap();
    assert_eq!(hash, blake3::hash(b"data").to_hex().as_str());
    let result = inbox
        .approve(approved)
        .unwrap()
        .execute(&journal, &AtomicBool::new(false))
        .unwrap();
    assert!(result.succeeded() && result.recorded());
    assert!(inbox.approve(approved).is_err());
    assert_eq!(fs::read(root.join("source.txt")).unwrap(), b"data");
    assert_eq!(fs::read(root.join("result.txt")).unwrap(), b"data");
    assert!(inspect_interrupted_copy(&journal, &result.operation_id).is_err());

    let id = journal
        .begin(
            OperationKind::Copy,
            &root.join("source.txt"),
            Some(&root.join("lost.txt")),
            4,
        )
        .unwrap();
    assert!(inspect_interrupted_copy(&journal, &id).is_ok());
    assert!(!root.join("lost.txt").exists());
}

#[test]
fn approved_copy_never_publishes_changed_or_cancelled_content_or_overwrites() {
    for alteration in ["content", "cancel", "collision"] {
        let fixture = tempfile::tempdir().unwrap();
        let root = fixture.path();
        let (journal, report) = setup(root);
        let mut inbox = ApprovalInbox::default();
        let id = inbox.submit_copy(&report, MAX_APPROVED_COPY_BYTES).unwrap();
        let approved = inbox.approve(id).unwrap();
        let cancel = AtomicBool::new(alteration == "cancel");
        if alteration == "content" {
            fs::write(root.join("source.txt"), "edit").unwrap();
        }
        if alteration == "collision" {
            fs::write(root.join("result.txt"), "keep").unwrap();
        }
        let result = approved.execute(&journal, &cancel).unwrap();
        assert!(!result.succeeded());
        assert!(result.recorded());
        if alteration == "collision" {
            assert_eq!(fs::read(root.join("result.txt")).unwrap(), b"keep");
        } else {
            assert!(!root.join("result.txt").exists());
        }
    }
}

#[test]
fn approved_copy_does_not_write_into_a_replaced_destination_folder() {
    let fixture = tempfile::tempdir().unwrap();
    let root = fixture.path();
    let (journal, _) = setup(root);
    let destination = root.join("destination");
    fs::create_dir(&destination).unwrap();
    let report = preview_workflow(
        &definition(),
        root,
        "source.txt",
        &destination,
        ScanCancellation::new(),
    )
    .unwrap();
    let mut inbox = ApprovalInbox::default();
    let id = inbox.submit_copy(&report, 4).unwrap();
    let approved = inbox.approve(id).unwrap();
    fs::rename(&destination, root.join("old-destination")).unwrap();
    fs::create_dir(&destination).unwrap();
    let result = approved.execute(&journal, &AtomicBool::new(false)).unwrap();
    assert!(!result.succeeded());
    assert!(!destination.join("result.txt").exists());
    assert!(!root.join("old-destination/result.txt").exists());
}

#[test]
fn reviewed_zip_move_rename_and_sync_revalidate_then_execute() {
    use fileonaut::core::compare_merge::{CompareContext, CompareOptions};
    use fileonaut::modules::fileflow::reviewed_action::ReviewedAction;
    for action in [
        Action::Move {
            destination: "moved.txt".into(),
        },
        Action::Rename {
            destination: "renamed.txt".into(),
        },
        Action::Zip {
            destination: "archive.zip".into(),
        },
        Action::Sync {
            destination: "right".into(),
        },
    ] {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let left = root.join("left");
        let right = root.join("right");
        fs::create_dir(&left).unwrap();
        fs::create_dir(&right).unwrap();
        fs::write(left.join("source.txt"), "data").unwrap();
        let journal = Journal::open(root.join("journal")).unwrap();
        let checkpoints = root.join("checkpoints");
        fs::create_dir(&checkpoints).unwrap();
        let mut workflow = definition();
        workflow.actions = vec![action.clone()];
        let mut ctx = CompareContext::new(CompareOptions::default(), ScanCancellation::new());
        let (base, src, dest) = match &action {
            Action::Sync { .. } => (root, "left", root),
            Action::Rename { .. } => (left.as_path(), "source.txt", left.as_path()),
            _ => (left.as_path(), "source.txt", right.as_path()),
        };
        let review =
            || preview_workflow(&workflow, base, src, dest, ScanCancellation::new()).unwrap();
        let pending = ReviewedAction::prepare(&review(), &mut ctx)
            .unwrap()
            .unwrap();
        fs::write(left.join("source.txt"), "edit").unwrap();
        assert!(pending.execute(&journal, &checkpoints, &mut ctx).is_err());
        assert!(right.read_dir().unwrap().next().is_none());
        assert!(left.join("source.txt").exists());
        let pending = ReviewedAction::prepare(&review(), &mut ctx)
            .unwrap()
            .unwrap();
        pending.execute(&journal, &checkpoints, &mut ctx).unwrap();
        match action {
            Action::Move { .. } => assert_eq!(fs::read(right.join("moved.txt")).unwrap(), b"edit"),
            Action::Rename { .. } => {
                assert_eq!(fs::read(left.join("renamed.txt")).unwrap(), b"edit")
            }
            Action::Sync { .. } => assert_eq!(fs::read(right.join("source.txt")).unwrap(), b"edit"),
            Action::Zip { .. } => {
                let mut archive =
                    zip::ZipArchive::new(fs::File::open(right.join("archive.zip")).unwrap())
                        .unwrap();
                let mut data = String::new();
                std::io::Read::read_to_string(&mut archive.by_index(0).unwrap(), &mut data)
                    .unwrap();
                assert_eq!(data, "edit");
            }
            _ => unreachable!(),
        }
    }
}

#[test]
fn multi_action_reviews_keep_order_and_preserve_the_source_on_a_stale_final_move() {
    use fileonaut::core::compare_merge::{CompareContext, CompareOptions};
    use fileonaut::modules::fileflow::reviewed_action::ReviewedAction;
    let fixture = tempfile::tempdir().unwrap();
    let root = fixture.path();
    let (journal, _) = setup(root);
    let mut workflow = definition();
    workflow.actions = vec![
        copy("copy.txt"),
        Action::Hash {},
        Action::Zip {
            destination: "out.zip".into(),
        },
        Action::Rename {
            destination: "renamed.txt".into(),
        },
    ];
    let report =
        preview_workflow(&workflow, root, "source.txt", root, ScanCancellation::new()).unwrap();
    let mut ctx = CompareContext::new(CompareOptions::default(), ScanCancellation::new());
    let actions = ReviewedAction::sequence(report, &mut ctx).unwrap();
    assert_eq!(actions.len(), 3);
    for action in &actions {
        let tr = action.localized_description(true);
        let en = action.description();
        assert!(tr.contains("Kaynak: ") && tr.contains("Hedef: "));
        assert!(en.contains("Source: ") && en.contains("Destination: "));
        let (from, to) = action.paths();
        for path in [from, to] {
            let literal = format!("{path:?}");
            assert!(tr.contains(&literal) && en.contains(&literal));
        }
    }
    let mut actions = actions.into_iter();
    for _ in 0..2 {
        actions
            .next()
            .unwrap()
            .execute(&journal, root, &mut ctx)
            .unwrap();
    }
    fs::write(root.join("source.txt"), "edit").unwrap();
    assert!(
        actions
            .next()
            .unwrap()
            .execute(&journal, root, &mut ctx)
            .is_err()
    );
    assert_eq!(fs::read(root.join("copy.txt")).unwrap(), b"data");
    assert!(root.join("out.zip").exists());
    assert!(!root.join("renamed.txt").exists());
    assert_eq!(fs::read(root.join("source.txt")).unwrap(), b"edit");
}
