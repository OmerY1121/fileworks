use fileonaut::modules::fileflow::{
    Action, Condition, FORMAT_VERSION, FileActionPlan, MAX_ACTIONS, MAX_CONDITIONS,
    MAX_DOCUMENT_BYTES, Trigger, Workflow, WorkflowError,
};
use serde_json::{Value, json};
use std::{
    fs,
    io::{self, Read},
};

fn copy(destination: &str) -> Action {
    Action::Copy {
        destination: destination.into(),
    }
}

fn workflow() -> Workflow {
    Workflow {
        name: "Sort reports".into(),
        trigger: Trigger::Manual {},
        conditions: Vec::new(),
        actions: vec![copy("sorted/report.csv")],
    }
}

fn parse(value: &Value) -> Result<Workflow, WorkflowError> {
    Workflow::from_json(value.to_string().as_bytes())
}

#[test]
fn versioned_json_preserves_typed_blocks_and_action_order() {
    let workflow = Workflow {
        trigger: Trigger::FileModified {
            folder: "incoming".into(),
        },
        conditions: vec![
            Condition::Extension {
                value: "csv".into(),
            },
            Condition::Size {
                min_bytes: 1,
                max_bytes: 50_000,
            },
        ],
        actions: vec![
            copy("backup/report.csv"),
            Action::Move {
                destination: "sorted/report.csv".into(),
            },
        ],
        ..workflow()
    };
    let encoded = workflow.to_json().unwrap();
    let document: Value = serde_json::from_slice(&encoded).unwrap();
    assert_eq!(document["version"], FORMAT_VERSION);
    assert_eq!(document["workflow"]["trigger"]["kind"], "file_modified");
    assert_eq!(document["workflow"]["actions"][1]["kind"], "move");
    assert_eq!(Workflow::from_json(encoded.as_slice()).unwrap(), workflow);
}

#[test]
fn future_versions_fail_before_v1_workflow_validation() {
    assert!(matches!(
        parse(&json!({"version": 2, "future_workflow": [1, 2]})),
        Err(WorkflowError::UnsupportedVersion(2))
    ));
}

#[test]
fn rejects_malformed_documents_unknown_fields_and_block_kinds() {
    let document: Value = serde_json::from_slice(&workflow().to_json().unwrap()).unwrap();
    for (path, value) in [
        ("/workflow/trigger", json!({"kind": "manual", "extra": 1})),
        ("/workflow/actions/0/kind", json!("delete")),
        (
            "/workflow/actions/0",
            json!({"kind":"copy", "destination":"new.txt", "overwrite":true}),
        ),
    ] {
        let mut invalid = document.clone();
        *invalid.pointer_mut(path).unwrap() = value;
        assert!(
            matches!(parse(&invalid), Err(WorkflowError::Json(_))),
            "{path}"
        );
    }
    let mut missing = document.clone();
    missing.as_object_mut().unwrap().remove("version");
    let mut unknown = document;
    unknown["unknown"] = json!(true);
    assert!(matches!(parse(&missing), Err(WorkflowError::Json(_))));
    assert!(matches!(parse(&unknown), Err(WorkflowError::Json(_))));
    for data in ["{", r#"{"version":1,"version":1}"#, "{} {}"] {
        assert!(matches!(
            Workflow::from_json(data.as_bytes()),
            Err(WorkflowError::Json(_))
        ));
    }
}

#[test]
fn bounds_input_bytes_and_preserves_io_errors() {
    let mut reader = io::repeat(b' ').take(MAX_DOCUMENT_BYTES as u64 + 2);
    assert!(matches!(
        Workflow::from_json(&mut reader),
        Err(WorkflowError::LimitExceeded(_))
    ));
    assert_eq!(reader.limit(), 1);

    let mut exact = workflow().to_json().unwrap();
    exact.resize(MAX_DOCUMENT_BYTES, b' ');
    assert_eq!(Workflow::from_json(exact.as_slice()).unwrap(), workflow());

    struct BrokenReader;
    impl io::Read for BrokenReader {
        fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
            Err(io::Error::other("read failed"))
        }
    }
    assert!(matches!(
        Workflow::from_json(BrokenReader),
        Err(WorkflowError::Io(error)) if error.kind() == io::ErrorKind::Other
    ));
}

#[test]
fn bounds_block_counts_and_text_during_import_and_export() {
    let mut model = workflow();
    model.actions.resize(MAX_ACTIONS, copy("report.csv"));
    model.conditions.resize(
        MAX_CONDITIONS,
        Condition::NameContains {
            value: "report".into(),
        },
    );
    assert!(model.to_json().is_ok());
    model.actions.push(copy("report.csv"));
    assert!(matches!(
        model.to_json(),
        Err(WorkflowError::LimitExceeded(_))
    ));
    let document = json!({ "version": FORMAT_VERSION, "workflow": model });
    assert!(matches!(
        parse(&document),
        Err(WorkflowError::LimitExceeded(_))
    ));

    model.actions.pop();
    model
        .conditions
        .push(Condition::ModifiedAfter { unix_seconds: 100 });
    assert!(matches!(
        model.validate(),
        Err(WorkflowError::LimitExceeded(_))
    ));
    model.conditions.pop();
    model.name = "é".repeat(513);
    assert!(matches!(
        model.validate(),
        Err(WorkflowError::LimitExceeded(_))
    ));
}

#[test]
fn rejects_invalid_workflow_fields_and_nonportable_paths() {
    for path in [
        "",
        "/outside",
        "../outside",
        "a/../b",
        "a//b",
        "C:/file",
        "a\\b",
        "a/NUL.txt",
        "file:stream",
        "trailing.",
    ] {
        let model = Workflow {
            actions: vec![copy(path)],
            ..workflow()
        };
        assert!(
            matches!(model.validate(), Err(WorkflowError::Invalid(_))),
            "{path:?}"
        );
    }
    let mut model = workflow();
    model.conditions.push(Condition::Size {
        min_bytes: 5,
        max_bytes: 4,
    });
    assert!(matches!(model.validate(), Err(WorkflowError::Invalid(_))));
    model.conditions.clear();
    model.trigger = Trigger::Interval { seconds: 0 };
    assert!(matches!(model.validate(), Err(WorkflowError::Invalid(_))));
    model.trigger = Trigger::Manual {};
    model.actions.clear();
    assert!(matches!(model.validate(), Err(WorkflowError::Invalid(_))));
}

#[test]
fn existing_copy_and_move_planners_inspect_files_without_mutation() {
    let fixture = tempfile::tempdir().unwrap();
    let root = fs::canonicalize(fixture.path()).unwrap();
    let source = root.join("original.csv");
    let copied = root.join("copy.csv");
    let moved = root.join("moved.csv");
    fs::write(&source, b"data").unwrap();

    assert!(matches!(
        copy("copy.csv").plan_file(&source, &root).unwrap(),
        FileActionPlan::Copy(plan) if plan.destination == copied && plan.bytes == 4
    ));
    let action = Action::Move {
        destination: "moved.csv".into(),
    };
    assert!(matches!(
        action.plan_file(&source, &root).unwrap(),
        FileActionPlan::Move(plan) if plan.destination() == moved && plan.bytes() == 4
    ));
    assert_eq!(fs::read(&source).unwrap(), b"data");
    assert!(!copied.exists());
    assert!(!moved.exists());
}

#[test]
fn planners_fail_closed_on_conflicts_and_unsafe_destination() {
    let fixture = tempfile::tempdir().unwrap();
    let root = fs::canonicalize(fixture.path()).unwrap();
    let source = root.join("original.csv");
    let existing = root.join("existing.csv");
    fs::write(&source, b"original").unwrap();
    fs::write(&existing, b"keep").unwrap();
    for action in [
        copy("existing.csv"),
        Action::Move {
            destination: "existing.csv".into(),
        },
    ] {
        assert!(matches!(
            action.plan_file(&source, &root),
            Err(WorkflowError::Io(error)) if error.kind() == io::ErrorKind::AlreadyExists
        ));
    }
    assert!(matches!(
        copy("../outside.csv").plan_file(&source, &root),
        Err(WorkflowError::Invalid(_))
    ));
    assert_eq!(fs::read(source).unwrap(), b"original");
    assert_eq!(fs::read(existing).unwrap(), b"keep");
}
