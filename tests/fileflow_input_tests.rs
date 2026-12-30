use fileworks::modules::fileflow::{
    Action, Condition, Trigger, Workflow, WorkflowError,
    engine::{RunState, StepHandler},
    inputs::{Event, FileFacts, FolderWatcher, IntervalTimer},
};
use std::{
    fs,
    num::NonZeroUsize,
    path::Path,
    time::{Duration, Instant},
};

fn workflow(trigger: Trigger) -> Workflow {
    Workflow {
        name: "Incoming reports".into(),
        trigger,
        conditions: vec![],
        actions: vec![Action::Copy {
            destination: "report.csv".into(),
        }],
    }
}

#[test]
fn dispatches_only_matching_manual_usb_and_interval_events() {
    let usb = workflow(Trigger::UsbConnected {
        volume_label: "Reports".into(),
    });
    assert!(usb.graph_for_event(&Event::Manual).unwrap().is_none());
    assert!(
        usb.graph_for_event(&Event::UsbConnected {
            volume_label: "Other".into()
        })
        .unwrap()
        .is_none()
    );
    assert!(
        usb.graph_for_event(&Event::UsbConnected {
            volume_label: "Reports".into()
        })
        .unwrap()
        .is_some()
    );
    assert!(
        workflow(Trigger::Manual {})
            .graph_for_event(&Event::Manual)
            .unwrap()
            .is_some()
    );

    let now = Instant::now();
    assert!(IntervalTimer::new(0, now).is_err());
    let mut timer = IntervalTimer::new(5, now).unwrap();
    let model = workflow(Trigger::Interval { seconds: 5 });
    assert_eq!(timer.poll(now + Duration::from_secs(4)), None);
    let later = now + Duration::from_secs(20);
    let event = timer.poll(later).unwrap();
    assert!(model.graph_for_event(&event).unwrap().is_some());
    assert_eq!(timer.poll(later), None);
    assert_eq!(timer.poll(now), None);
}

#[test]
fn watcher_emits_new_and_modified_files_once_without_visiting_nested_folders() {
    let fixture = tempfile::tempdir().unwrap();
    let folder = fixture.path().join("in");
    fs::create_dir_all(folder.join("nested")).unwrap();
    fs::write(folder.join("old.txt"), "old").unwrap();
    let mut watcher =
        FolderWatcher::new(fixture.path(), "in", NonZeroUsize::new(12).unwrap()).unwrap();
    assert!(watcher.poll().unwrap().is_empty());
    fs::write(folder.join("nested/ignored.txt"), "ignored").unwrap();
    fs::write(folder.join("new.txt"), "new").unwrap();
    fs::write(folder.join("old.txt"), "changed size").unwrap();
    let events = watcher.poll().unwrap();
    assert_eq!(
        events,
        [
            Event::Created(Path::new("in/new.txt").into()),
            Event::Modified(Path::new("in/old.txt").into()),
        ]
    );
    let created = workflow(Trigger::FileCreated {
        folder: "in".into(),
    });
    let modified = workflow(Trigger::FileModified {
        folder: "in".into(),
    });
    assert!(created.graph_for_event(&events[0]).unwrap().is_some());
    assert!(created.graph_for_event(&events[1]).unwrap().is_none());
    assert!(modified.graph_for_event(&events[1]).unwrap().is_some());
    assert!(
        created
            .graph_for_event(&Event::Created("../in/new.txt".into()))
            .is_err()
    );
    assert!(watcher.poll().unwrap().is_empty());
}

#[test]
fn watch_limit_failure_keeps_previous_baseline() {
    let fixture = tempfile::tempdir().unwrap();
    let folder = fixture.path().join("in");
    fs::create_dir(&folder).unwrap();
    let mut watcher = FolderWatcher::new(fixture.path(), "in", NonZeroUsize::MIN).unwrap();
    fs::write(folder.join("a.txt"), "a").unwrap();
    fs::write(folder.join("b.txt"), "b").unwrap();
    assert!(matches!(
        watcher.poll(),
        Err(WorkflowError::LimitExceeded(_))
    ));
    fs::remove_file(folder.join("b.txt")).unwrap();
    assert_eq!(
        watcher.poll().unwrap(),
        [Event::Created(Path::new("in/a.txt").into())]
    );
}

#[cfg(unix)]
#[test]
fn watcher_and_metadata_reject_linked_roots_and_skip_linked_files() {
    use std::os::unix::fs::symlink;
    let fixture = tempfile::tempdir().unwrap();
    let root = fixture.path();
    fs::create_dir(root.join("in")).unwrap();
    fs::write(root.join("outside.txt"), "outside").unwrap();
    symlink(root.join("in"), root.join("alias")).unwrap();
    assert!(FolderWatcher::new(root, "alias", NonZeroUsize::MIN).is_err());
    let mut watcher = FolderWatcher::new(root, "in", NonZeroUsize::MIN).unwrap();
    symlink(root.join("outside.txt"), root.join("in/link.txt")).unwrap();
    assert!(watcher.poll().unwrap().is_empty());
    assert!(FileFacts::capture(root, Path::new("in/link.txt")).is_err());
}

#[test]
fn real_file_metadata_drives_combined_filter_steps() {
    struct Filter<'a>(&'a FileFacts, usize);
    impl StepHandler for Filter<'_> {
        type Error = WorkflowError;
        fn evaluate(&mut self, condition: &Condition) -> Result<bool, WorkflowError> {
            self.0.matches(condition)
        }
        fn act(&mut self, _: &Action) -> Result<(), WorkflowError> {
            self.1 += 1;
            Ok(())
        }
    }
    let fixture = tempfile::tempdir().unwrap();
    fs::create_dir(fixture.path().join("in")).unwrap();
    fs::write(fixture.path().join("in/report.CSV"), "data").unwrap();
    let path = Path::new("in/report.CSV");
    let facts = FileFacts::capture(fixture.path(), path).unwrap();
    assert!(
        facts
            .matches(&Condition::ModifiedAfter { unix_seconds: 0 })
            .unwrap()
    );
    assert!(
        !facts
            .matches(&Condition::PathPrefix { path: "i".into() })
            .unwrap()
    );
    let mut model = workflow(Trigger::FileCreated {
        folder: "in".into(),
    });
    model.conditions = vec![
        Condition::Extension {
            value: "csv".into(),
        },
        Condition::NameContains {
            value: "report".into(),
        },
        Condition::PathPrefix { path: "in".into() },
        Condition::Size {
            min_bytes: 4,
            max_bytes: 4,
        },
    ];
    let event = Event::Created(path.into());
    let graph = model.graph_for_event(&event).unwrap().unwrap();
    let mut run = graph.start();
    let mut filter = Filter(&facts, 0);
    for _ in 0..5 {
        run.step(&mut filter).unwrap();
    }
    assert_eq!(run.state(), RunState::Completed);
    assert_eq!(filter.1, 1);
}

#[test]
fn watching_the_selected_folder_only_matches_direct_children() {
    let fixture = tempfile::tempdir().unwrap();
    let root = fixture.path();
    fs::create_dir(root.join("nested")).unwrap();
    let mut watcher = FolderWatcher::new(root, ".", NonZeroUsize::new(12).unwrap()).unwrap();
    let model = workflow(Trigger::FileCreated { folder: ".".into() });
    model.validate().unwrap();
    fs::write(root.join("nested/ignored.txt"), "ignore").unwrap();
    fs::write(root.join("örnek.txt"), "data").unwrap();
    let events = watcher.poll().unwrap();
    assert_eq!(events, [Event::Created("örnek.txt".into())]);
    assert!(model.graph_for_event(&events[0]).unwrap().is_some());
    assert!(
        model
            .graph_for_event(&Event::Created("nested/ignored.txt".into()))
            .unwrap()
            .is_none()
    );
    assert!(FolderWatcher::new(root, "..", NonZeroUsize::MIN).is_err());
}
