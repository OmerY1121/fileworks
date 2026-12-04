use fileworks::core::hashing::HashAlgorithm;
use fileworks::core::scanner::ScanOptions;
use fileworks::core::storage::{
    AdvancedDuplicateReport, DuplicateFilter, DuplicateSelection, ScanCancellation, ScanLimits,
    find_advanced_duplicates, query_duplicate_groups, recommend_duplicate_keep,
};
use std::fs;
use std::path::Path;
use std::time::{Duration, UNIX_EPOCH};
use tempfile::tempdir;

fn analyze(root: &Path) -> AdvancedDuplicateReport {
    find_advanced_duplicates(
        &[root.to_path_buf()],
        &ScanOptions::default(),
        ScanLimits::default(),
        HashAlgorithm::Blake3,
        &ScanCancellation::new(),
    )
    .unwrap()
}

fn three_copies(root: &Path) -> AdvancedDuplicateReport {
    for name in ["a.txt", "b.txt", "c.txt"] {
        fs::write(root.join(name), b"same").unwrap();
    }

    analyze(root)
}

fn two_groups(root: &Path) -> AdvancedDuplicateReport {
    fs::write(root.join("a"), b"abc").unwrap();
    fs::write(root.join("b"), b"abc").unwrap();
    fs::write(root.join("c"), b"12345678").unwrap();
    fs::write(root.join("d"), b"12345678").unwrap();

    analyze(root)
}

#[test]
fn selection_starts_empty() {
    let root = tempdir().unwrap();
    let report = three_copies(root.path());

    let selection = DuplicateSelection::new(&report).unwrap();
    let summary = selection.summary();

    assert_eq!(summary.selected_copies, 0);
    assert_eq!(summary.selected_paths, 0);
    assert_eq!(summary.potential_logical_bytes, 0);
    assert!(summary.source_scan_complete);
}

#[test]
fn last_independent_copy_cannot_be_selected() {
    let root = tempdir().unwrap();
    let report = three_copies(root.path());

    let mut selection = DuplicateSelection::new(&report).unwrap();

    selection.set_copy(0, 0, true).unwrap();
    selection.set_copy(0, 1, true).unwrap();

    assert!(selection.set_copy(0, 2, true).is_err());
    assert!(!selection.is_selected(0, 2));
    assert_eq!(selection.summary().selected_copies, 2);
}

#[test]
fn repeated_selection_is_idempotent() {
    let root = tempdir().unwrap();
    let report = three_copies(root.path());

    let mut selection = DuplicateSelection::new(&report).unwrap();

    selection.set_copy(0, 0, true).unwrap();
    selection.set_copy(0, 0, true).unwrap();

    assert_eq!(selection.summary().selected_copies, 1);

    selection.set_copy(0, 0, false).unwrap();
    selection.set_copy(0, 0, false).unwrap();

    assert_eq!(selection.summary().selected_copies, 0);
}

#[test]
fn clearing_group_preserves_other_selections() {
    let root = tempdir().unwrap();
    let report = two_groups(root.path());

    let mut selection = DuplicateSelection::new(&report).unwrap();

    selection.set_copy(0, 0, true).unwrap();
    selection.set_copy(1, 0, true).unwrap();

    selection.clear_group(0).unwrap();

    assert!(!selection.is_selected(0, 0));
    assert!(selection.is_selected(1, 0));

    selection.clear();

    assert_eq!(selection.summary().selected_copies, 0);
}

#[test]
fn group_keep_action_replaces_previous_selection() {
    let root = tempdir().unwrap();
    let report = three_copies(root.path());

    let mut selection = DuplicateSelection::new(&report).unwrap();

    selection.select_all_except(0, 0).unwrap();
    assert!(!selection.is_selected(0, 0));

    selection.select_all_except(0, 2).unwrap();

    assert!(selection.is_selected(0, 0));
    assert!(selection.is_selected(0, 1));
    assert!(!selection.is_selected(0, 2));
}

#[test]
fn bulk_selection_preserves_one_copy_per_group() {
    let root = tempdir().unwrap();
    let report = two_groups(root.path());

    let mut selection = DuplicateSelection::new(&report).unwrap();

    selection.select_recommended(None);

    let summary = selection.summary();

    assert_eq!(summary.selected_groups, 2);
    assert_eq!(summary.selected_copies, 2);
    assert_eq!(summary.potential_logical_bytes, 11);
}

#[test]
fn preferred_directory_has_priority() {
    let root = tempdir().unwrap();

    fs::create_dir(root.path().join("keep")).unwrap();

    fs::write(root.path().join("a"), b"same").unwrap();
    fs::write(root.path().join("keep/z"), b"same").unwrap();

    let report = analyze(root.path());

    let preferred = fs::canonicalize(root.path().join("keep")).unwrap();

    let group = &report.groups[0];

    let keep = recommend_duplicate_keep(group, Some(&preferred)).unwrap();

    assert!(group.copies[keep].paths[0].starts_with(preferred));
}

#[test]
fn more_known_hard_links_are_preferred() {
    let root = tempdir().unwrap();

    fs::write(root.path().join("a"), b"same").unwrap();
    fs::write(root.path().join("b"), b"same").unwrap();

    fs::hard_link(root.path().join("b"), root.path().join("c")).unwrap();

    let report = analyze(root.path());
    let group = &report.groups[0];

    let keep = recommend_duplicate_keep(group, None).unwrap();

    assert_eq!(group.copies[keep].paths.len(), 2);
}

#[test]
fn oldest_known_date_is_recommended() {
    let root = tempdir().unwrap();
    let mut report = three_copies(root.path());

    let group = &mut report.groups[0];

    group.copies[0].modified = None;
    group.copies[1].modified = Some(UNIX_EPOCH + Duration::from_secs(200));
    group.copies[2].modified = Some(UNIX_EPOCH + Duration::from_secs(100));

    assert_eq!(recommend_duplicate_keep(group, None), Some(2),);
}

#[test]
fn equal_dates_use_deterministic_path_order() {
    let root = tempdir().unwrap();
    let mut report = three_copies(root.path());

    let group = &mut report.groups[0];

    for copy in &mut group.copies {
        copy.modified = Some(UNIX_EPOCH);
    }

    assert_eq!(recommend_duplicate_keep(group, None), Some(0),);
}

#[test]
fn size_filter_limits_matching_groups() {
    let root = tempdir().unwrap();
    let report = two_groups(root.path());

    let filter = DuplicateFilter {
        min_bytes: Some(5),
        max_bytes: Some(10),
        ..Default::default()
    };

    let groups = query_duplicate_groups(&report, &filter, 0, 10).unwrap();

    assert_eq!(groups.len(), 1);
    assert_eq!(report.groups[groups[0]].size, 8);
}

#[test]
fn folder_filter_respects_component_boundaries() {
    let root = tempdir().unwrap();

    fs::create_dir(root.path().join("docs")).unwrap();
    fs::create_dir(root.path().join("docs_backup")).unwrap();

    fs::write(root.path().join("docs_backup/a"), b"same").unwrap();

    fs::write(root.path().join("b"), b"same").unwrap();

    let report = analyze(root.path());

    let filter = DuplicateFilter {
        within: Some(fs::canonicalize(root.path().join("docs")).unwrap()),
        ..Default::default()
    };

    assert!(
        query_duplicate_groups(&report, &filter, 0, 10)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn date_filter_ignores_unknown_dates() {
    let root = tempdir().unwrap();
    let mut report = three_copies(root.path());

    for copy in &mut report.groups[0].copies {
        copy.modified = None;
    }

    let filter = DuplicateFilter {
        modified_before: Some(UNIX_EPOCH + Duration::from_secs(200)),
        ..Default::default()
    };

    assert!(
        query_duplicate_groups(&report, &filter, 0, 10)
            .unwrap()
            .is_empty()
    );

    report.groups[0].copies[1].modified = Some(UNIX_EPOCH + Duration::from_secs(100));

    assert_eq!(
        query_duplicate_groups(&report, &filter, 0, 10).unwrap(),
        vec![0],
    );
}

#[test]
fn groups_are_sorted_and_paginated() {
    let root = tempdir().unwrap();
    let report = two_groups(root.path());

    let filter = DuplicateFilter::default();

    let first = query_duplicate_groups(&report, &filter, 0, 1).unwrap();

    let second = query_duplicate_groups(&report, &filter, 1, 1).unwrap();

    assert_eq!(report.groups[first[0]].size, 8);
    assert_eq!(report.groups[second[0]].size, 3);
}

#[test]
fn invalid_selection_and_query_are_rejected() {
    let root = tempdir().unwrap();
    let report = three_copies(root.path());

    let mut selection = DuplicateSelection::new(&report).unwrap();

    assert!(selection.set_copy(99, 0, true).is_err());
    assert!(selection.set_copy(0, 99, true).is_err());
    assert!(selection.select_all_except(0, 99).is_err());

    let filter = DuplicateFilter {
        min_bytes: Some(10),
        max_bytes: Some(1),
        ..Default::default()
    };

    assert!(query_duplicate_groups(&report, &filter, 0, 10).is_err());

    for limit in [0, 1001] {
        assert!(query_duplicate_groups(&report, &DuplicateFilter::default(), 0, limit,).is_err());
    }

    assert_eq!(selection.summary().selected_copies, 0);
}

#[test]
fn incomplete_report_retains_warning_status() {
    let root = tempdir().unwrap();
    let mut report = three_copies(root.path());

    report.complete = false;

    let mut selection = DuplicateSelection::new(&report).unwrap();

    selection.select_recommended(None);

    assert!(!selection.summary().source_scan_complete);
    assert_eq!(selection.summary().selected_copies, 2);
}

#[test]
fn malformed_groups_are_rejected() {
    let root = tempdir().unwrap();
    let mut report = three_copies(root.path());

    let duplicate = report.groups[0].copies[0].clone();

    report.groups[0].copies.push(duplicate);

    assert!(DuplicateSelection::new(&report).is_err());
}

#[test]
fn hard_link_selection_counts_identity_once_and_preserves_files() {
    let root = tempdir().unwrap();

    fs::write(root.path().join("a"), b"same").unwrap();

    fs::hard_link(root.path().join("a"), root.path().join("alias")).unwrap();

    fs::write(root.path().join("b"), b"same").unwrap();

    let report = analyze(root.path());

    let index = report.groups[0]
        .copies
        .iter()
        .position(|copy| copy.paths.len() == 2)
        .unwrap();

    let mut selection = DuplicateSelection::new(&report).unwrap();

    selection.set_copy(0, index, true).unwrap();

    let summary = selection.summary();

    assert_eq!(summary.selected_copies, 1);
    assert_eq!(summary.selected_paths, 2);
    assert_eq!(summary.potential_logical_bytes, 4);
    assert_eq!(selection.selected_paths().len(), 2);

    for name in ["a", "alias", "b"] {
        assert_eq!(fs::read(root.path().join(name)).unwrap(), b"same",);
    }
}
