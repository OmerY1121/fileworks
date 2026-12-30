use fileworks::{
    core::{compare_merge::CompareOutcome, storage::ScanCancellation},
    modules::fileflow::{
        Action, Condition, Trigger, Workflow,
        engine::RunState,
        preview::{Review, StepPreview, preview_rename_batch, preview_workflow},
    },
};
use std::{fs, path::Path};

fn workflow(actions: Vec<Action>) -> Workflow {
    Workflow {
        name: "Preview".into(),
        trigger: Trigger::Manual {},
        conditions: vec![],
        actions,
    }
}

fn copy(path: &str) -> Action {
    Action::Copy {
        destination: path.into(),
    }
}

fn preview(
    model: &Workflow,
    root: &Path,
    source: &str,
) -> fileworks::modules::fileflow::preview::WorkflowPreview {
    preview_workflow(model, root, source, root, ScanCancellation::new()).unwrap()
}

#[test]
fn copy_hash_zip_and_compare_preview_reports_reads_and_payload_without_files() {
    let fixture = tempfile::tempdir().unwrap();
    let root = fixture.path();
    fs::write(root.join("a.txt"), "data").unwrap();
    fs::write(root.join("b.txt"), "data").unwrap();
    let model = workflow(vec![
        Action::Hash {},
        Action::Compare {
            other: "b.txt".into(),
        },
        copy("copy.txt"),
        Action::Zip {
            destination: "report.zip".into(),
        },
    ]);
    assert_eq!(
        Workflow::from_json(model.to_json().unwrap().as_slice()).unwrap(),
        model
    );
    let report = preview(&model, root, "a.txt");
    assert_eq!(report.state, RunState::Completed);
    assert!(
        matches!(&report.steps[0], StepPreview::Hash { blake3 } if blake3 == &blake3::hash(b"data").to_hex().to_string())
    );
    assert!(matches!(
        report.steps[1],
        StepPreview::Compare {
            outcome: CompareOutcome::IdenticalContent
        }
    ));
    assert_eq!(
        report
            .steps
            .iter()
            .map(StepPreview::review)
            .collect::<Vec<_>>(),
        [
            Review::ReadOnly,
            Review::ReadOnly,
            Review::NewOutput,
            Review::NewOutput
        ]
    );
    assert_eq!(report.destination_payload_bytes(), 8);
    assert!(!root.join("copy.txt").exists());
    assert!(!root.join("report.zip").exists());
}

#[test]
fn sandbox_reports_sync_copy_payload_without_deleting_right_only_files() {
    let fixture = tempfile::tempdir().unwrap();
    let root = fixture.path();
    fs::create_dir(root.join("left")).unwrap();
    fs::create_dir(root.join("right")).unwrap();
    fs::write(root.join("left/a.txt"), "hello").unwrap();
    fs::write(root.join("right/keep.txt"), "keep").unwrap();
    let model = workflow(vec![Action::Sync {
        destination: "right".into(),
    }]);
    let report = preview(&model, root, "left");
    assert_eq!(report.destination_payload_bytes(), 5);
    let StepPreview::Sync(sync) = &report.steps[0] else {
        panic!("expected sync preview");
    };
    assert_eq!(sync.summary.retained, 1);
    assert_eq!(sync.summary.deletions, 0);
    assert!(!root.join("right/a.txt").exists());
    assert_eq!(fs::read(root.join("right/keep.txt")).unwrap(), b"keep");
}

#[test]
fn preview_skips_failed_filters_and_rejects_cancellation_and_virtual_dependencies() {
    let fixture = tempfile::tempdir().unwrap();
    let root = fixture.path();
    fs::write(root.join("a.txt"), "data").unwrap();
    let mut model = workflow(vec![copy("b.txt")]);
    model.conditions.push(Condition::Extension {
        value: "csv".into(),
    });
    let report = preview(&model, root, "a.txt");
    assert_eq!(report.state, RunState::Skipped);
    assert!(report.steps.is_empty());
    let cancel = ScanCancellation::new();
    cancel.cancel();
    assert!(preview_workflow(&model, root, "a.txt", root, cancel).is_err());

    for actions in [
        vec![copy("b.txt"), copy("b.txt")],
        vec![
            copy("b.txt"),
            Action::Compare {
                other: "b.txt".into(),
            },
        ],
        vec![
            Action::Move {
                destination: "b.txt".into(),
            },
            Action::Hash {},
        ],
    ] {
        assert!(
            preview_workflow(
                &workflow(actions),
                root,
                "a.txt",
                root,
                ScanCancellation::new()
            )
            .is_err()
        );
    }
    assert_eq!(fs::read(root.join("a.txt")).unwrap(), b"data");
    assert!(!root.join("b.txt").exists());
}

#[test]
fn batch_rename_preflights_same_directory_destinations_and_rejects_collisions() {
    let fixture = tempfile::tempdir().unwrap();
    let root = fixture.path();
    fs::create_dir(root.join("nested")).unwrap();
    fs::write(root.join("a.txt"), "a").unwrap();
    fs::write(root.join("b.txt"), "b").unwrap();
    assert_eq!(
        preview_rename_batch(root, &[("a.txt", "one.txt"), ("b.txt", "two.txt")])
            .unwrap()
            .len(),
        2
    );
    for renames in [
        [("a.txt", "one.txt"), ("b.txt", "one.txt")],
        [("a.txt", "b.txt"), ("b.txt", "a.txt")],
        [("a.txt", "one.txt"), ("b.txt", "nested/two.txt")],
    ] {
        assert!(preview_rename_batch(root, &renames).is_err());
    }
    assert_eq!(fs::read(root.join("a.txt")).unwrap(), b"a");
    assert_eq!(fs::read(root.join("b.txt")).unwrap(), b"b");
    assert!(!root.join("one.txt").exists());
}

#[test]
fn original_name_copy_uses_only_the_leaf_and_never_overwrites() {
    let src = tempfile::tempdir().unwrap();
    let dst = tempfile::tempdir().unwrap();
    fs::create_dir(src.path().join("in")).unwrap();
    fs::write(src.path().join("in/örnek.pdf"), "test").unwrap();
    let model = workflow(vec![Action::CopyOriginal {}]);
    assert_eq!(
        Workflow::from_json(model.to_json().unwrap().as_slice()).unwrap(),
        model
    );
    let check = || {
        preview_workflow(
            &model,
            src.path(),
            "in/örnek.pdf",
            dst.path(),
            ScanCancellation::new(),
        )
    };
    let result = check().unwrap();
    let StepPreview::File(fileworks::modules::fileflow::FileActionPlan::Copy(plan)) =
        &result.steps[0]
    else {
        panic!("expected a copy plan");
    };
    assert_eq!(
        plan.destination,
        fs::canonicalize(dst.path()).unwrap().join("örnek.pdf")
    );
    assert!(!plan.destination.exists());
    fs::write(&plan.destination, "keep").unwrap();
    assert!(check().is_err());
    assert_eq!(fs::read(&plan.destination).unwrap(), b"keep");
    assert!(workflow(vec![copy(".")]).validate().is_err());
}
