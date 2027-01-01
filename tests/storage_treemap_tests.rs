use fileonaut::core::storage::{
    DirectoryReport, FileCategory, ScanCancellation, ScanLimits, TreemapKind, analyze_directory,
    build_treemap,
};
use std::fs;
use std::num::NonZeroUsize;
use std::path::Path;
use tempfile::tempdir;

fn analyze(root: &Path) -> DirectoryReport {
    analyze_directory(root, ScanLimits::default(), &ScanCancellation::new()).unwrap()
}

fn write_file(root: &Path, name: &str, size: usize) {
    fs::write(root.join(name), vec![0u8; size]).unwrap();
}

fn approximately_equal(a: f64, b: f64) {
    assert!((a - b).abs() < 1e-9, "{a} != {b}");
}

#[test]
fn treemap_preserves_direct_child_totals() {
    let root = tempdir().unwrap();

    fs::create_dir(root.path().join("nested")).unwrap();
    write_file(root.path(), "nested/a.txt", 30);
    write_file(root.path(), "b.txt", 70);

    let report = analyze(root.path());
    let map = build_treemap(&report, root.path(), 20).unwrap();

    assert_eq!(map.logical_bytes, 100);
    assert_eq!(map.tiles.len(), 2);
    assert_eq!(
        map.tiles
            .iter()
            .map(|tile| tile.item.logical_bytes)
            .sum::<u128>(),
        100,
    );

    assert!(map.complete);
}

#[test]
fn drill_down_reuses_existing_inventory() {
    let root = tempdir().unwrap();
    let child = root.path().join("nested");

    fs::create_dir(&child).unwrap();
    write_file(&child, "a.txt", 15);
    write_file(&child, "b.txt", 25);
    write_file(root.path(), "outside.txt", 100);

    let report = analyze(root.path());

    let map = build_treemap(&report, &child, 20).unwrap();

    assert_eq!(map.root, child);
    assert_eq!(map.logical_bytes, 40);
    assert_eq!(map.tiles.len(), 2);
}

#[test]
fn category_totals_respect_selected_directory() {
    let root = tempdir().unwrap();
    let child = root.path().join("pictures");

    fs::create_dir(&child).unwrap();

    write_file(&child, "a.jpg", 10);
    write_file(&child, "b.png", 20);
    write_file(root.path(), "outside.jpg", 100);

    let report = analyze(root.path());
    let map = build_treemap(&report, &child, 20).unwrap();

    let images = map
        .categories
        .iter()
        .find(|usage| usage.category == FileCategory::Image)
        .unwrap();

    assert_eq!(images.logical_bytes, 30);
    assert_eq!(images.file_count, 2);
}

#[test]
fn rectangle_areas_match_file_sizes() {
    let root = tempdir().unwrap();

    write_file(root.path(), "a.txt", 50);
    write_file(root.path(), "b.txt", 30);
    write_file(root.path(), "c.txt", 20);

    let report = analyze(root.path());
    let map = build_treemap(&report, root.path(), 20).unwrap();

    for tile in &map.tiles {
        approximately_equal(tile.rect.area(), tile.item.logical_bytes as f64 / 100.0);
    }

    approximately_equal(map.tiles.iter().map(|tile| tile.rect.area()).sum(), 1.0);
}

#[test]
fn rectangles_remain_inside_layout_bounds() {
    let root = tempdir().unwrap();

    for i in 1..30 {
        write_file(root.path(), &format!("{i}.txt"), i);
    }

    let report = analyze(root.path());
    let map = build_treemap(&report, root.path(), 50).unwrap();

    for tile in map.tiles {
        let rect = tile.rect;

        assert!(rect.x >= 0.0);
        assert!(rect.y >= 0.0);
        assert!(rect.width > 0.0);
        assert!(rect.height > 0.0);

        assert!(rect.x + rect.width <= 1.0 + 1e-9);
        assert!(rect.y + rect.height <= 1.0 + 1e-9);
    }
}

#[test]
fn rectangles_do_not_overlap() {
    let root = tempdir().unwrap();

    for i in 1..25 {
        write_file(root.path(), &format!("{i}.txt"), i);
    }

    let report = analyze(root.path());
    let map = build_treemap(&report, root.path(), 50).unwrap();

    for (index, first) in map.tiles.iter().enumerate() {
        let a = first.rect;

        for second in map.tiles.iter().skip(index + 1) {
            let b = second.rect;

            let overlap_width = (a.x + a.width).min(b.x + b.width) - a.x.max(b.x);

            let overlap_height = (a.y + a.height).min(b.y + b.height) - a.y.max(b.y);

            assert!(overlap_width <= 1e-9 || overlap_height <= 1e-9);
        }
    }
}

#[test]
fn groups_small_entries_without_losing_bytes() {
    let root = tempdir().unwrap();

    for i in 1..=10 {
        write_file(root.path(), &format!("{i}.txt"), i);
    }

    let report = analyze(root.path());
    let map = build_treemap(&report, root.path(), 4).unwrap();

    assert_eq!(map.tiles.len(), 4);
    assert_eq!(map.grouped_entries, 7);
    assert_eq!(map.logical_bytes, 55);

    let other = map
        .tiles
        .iter()
        .find(|tile| tile.item.kind == TreemapKind::Other)
        .unwrap();

    assert_eq!(other.item.logical_bytes, 28);
    assert_eq!(other.item.entry_count, 7);
    assert!(other.item.path.is_none());
}

#[test]
fn single_tile_limit_groups_everything() {
    let root = tempdir().unwrap();

    write_file(root.path(), "a.txt", 10);
    write_file(root.path(), "b.txt", 20);

    let report = analyze(root.path());
    let map = build_treemap(&report, root.path(), 1).unwrap();

    assert_eq!(map.tiles.len(), 1);
    assert_eq!(map.grouped_entries, 2);
    assert_eq!(map.tiles[0].item.logical_bytes, 30);

    approximately_equal(map.tiles[0].rect.area(), 1.0);
}

#[test]
fn zero_byte_entries_are_counted_separately() {
    let root = tempdir().unwrap();

    write_file(root.path(), "empty.txt", 0);
    write_file(root.path(), "data.txt", 10);
    fs::create_dir(root.path().join("empty")).unwrap();

    let report = analyze(root.path());
    let map = build_treemap(&report, root.path(), 20).unwrap();

    assert_eq!(map.total_entries, 3);
    assert_eq!(map.zero_size_entries, 2);
    assert_eq!(map.tiles.len(), 1);
}

#[test]
fn empty_directory_produces_empty_treemap() {
    let root = tempdir().unwrap();

    let report = analyze(root.path());
    let map = build_treemap(&report, root.path(), 20).unwrap();

    assert!(map.tiles.is_empty());
    assert_eq!(map.logical_bytes, 0);
    assert_eq!(map.total_entries, 0);
}

#[test]
fn incomplete_scan_remains_incomplete() {
    let root = tempdir().unwrap();

    for i in 0..5 {
        write_file(root.path(), &format!("{i}.txt"), 10);
    }

    let limits = ScanLimits {
        max_visited_entries: NonZeroUsize::new(2).unwrap(),
        ..ScanLimits::default()
    };

    let report = analyze_directory(root.path(), limits, &ScanCancellation::new()).unwrap();

    let map = build_treemap(&report, root.path(), 20).unwrap();

    assert!(!map.complete);
    assert_eq!(map.logical_bytes, 20);
    assert_eq!(map.tiles.len(), 2);
}

#[test]
fn cancelled_scan_produces_no_false_results() {
    let root = tempdir().unwrap();

    write_file(root.path(), "a.txt", 10);

    let cancellation = ScanCancellation::new();
    cancellation.cancel();

    let report = analyze_directory(root.path(), ScanLimits::default(), &cancellation).unwrap();

    let map = build_treemap(&report, root.path(), 20).unwrap();

    assert!(!map.complete);
    assert!(map.tiles.is_empty());
}

#[test]
fn rejects_unknown_directory() {
    let root = tempdir().unwrap();

    let report = analyze(root.path());

    assert!(build_treemap(&report, root.path().join("missing"), 20,).is_err());
}

#[test]
fn rejects_scope_outside_scan_root() {
    let root = tempdir().unwrap();
    let outside = tempdir().unwrap();

    let report = analyze(root.path());

    assert!(build_treemap(&report, outside.path(), 20).is_err());
}

#[test]
fn rejects_invalid_tile_limits() {
    let root = tempdir().unwrap();
    let report = analyze(root.path());

    for limit in [0, 257, usize::MAX] {
        assert!(build_treemap(&report, root.path(), limit).is_err());
    }
}

#[test]
fn layout_is_deterministic_and_read_only() {
    let root = tempdir().unwrap();

    write_file(root.path(), "b.txt", 20);
    write_file(root.path(), "a.txt", 20);

    let report = analyze(root.path());

    let first = build_treemap(&report, root.path(), 20).unwrap();

    let second = build_treemap(&report, root.path(), 20).unwrap();

    assert_eq!(first, second);

    assert_eq!(
        first.tiles[0].item.path.as_deref(),
        Some(root.path().join("a.txt").as_path()),
    );

    assert_eq!(fs::read(root.path().join("a.txt")).unwrap(), vec![0u8; 20],);
}
