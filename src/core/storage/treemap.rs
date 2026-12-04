use super::{CategoryUsage, DirectoryReport, FileCategory, classify_file};
use std::io;
use std::path::{Path, PathBuf};

pub const MAX_TREEMAP_TILES: usize = 256;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TreemapKind {
    Directory,
    File,
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TreemapItem {
    pub path: Option<PathBuf>,
    pub kind: TreemapKind,
    pub category: Option<FileCategory>,
    pub logical_bytes: u128,
    pub entry_count: usize,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TreemapRect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl TreemapRect {
    pub fn area(&self) -> f64 {
        self.width * self.height
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct TreemapTile {
    pub item: TreemapItem,
    pub rect: TreemapRect,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TreemapReport {
    pub root: PathBuf,
    pub complete: bool,
    pub logical_bytes: u128,
    pub total_entries: usize,
    pub zero_size_entries: usize,
    pub grouped_entries: usize,
    pub categories: Vec<CategoryUsage>,
    pub tiles: Vec<TreemapTile>,
}

fn layout(items: &[TreemapItem], rect: TreemapRect, output: &mut Vec<TreemapTile>) {
    if items.is_empty() {
        return;
    }

    if items.len() == 1 {
        output.push(TreemapTile {
            item: items[0].clone(),
            rect,
        });

        return;
    }

    let total: u128 = items.iter().map(|item| item.logical_bytes).sum();

    let mut prefix = 0u128;
    let mut best_prefix = 0u128;
    let mut best_index = 1;
    let mut best_difference = u128::MAX;

    // Select the partition nearest to equal area.
    for (index, item) in items.iter().take(items.len() - 1).enumerate() {
        prefix += item.logical_bytes;

        let difference = prefix.abs_diff(total - prefix);

        if difference < best_difference {
            best_difference = difference;
            best_prefix = prefix;
            best_index = index + 1;
        }
    }

    let first_fraction = best_prefix as f64 / total as f64;

    let second_fraction = (total - best_prefix) as f64 / total as f64;

    let (first, second) = if rect.width >= rect.height {
        let first_width = rect.width * first_fraction;

        (
            TreemapRect {
                width: first_width,
                ..rect
            },
            TreemapRect {
                x: rect.x + first_width,
                width: rect.width * second_fraction,
                ..rect
            },
        )
    } else {
        let first_height = rect.height * first_fraction;

        (
            TreemapRect {
                height: first_height,
                ..rect
            },
            TreemapRect {
                y: rect.y + first_height,
                height: rect.height * second_fraction,
                ..rect
            },
        )
    };

    let (left, right) = items.split_at(best_index);

    layout(left, first, output);
    layout(right, second, output);
}

fn scoped_categories(report: &DirectoryReport, scope: &Path) -> Vec<CategoryUsage> {
    let mut categories: Vec<_> = report
        .categories
        .iter()
        .map(|usage| CategoryUsage {
            category: usage.category,
            file_count: 0,
            logical_bytes: 0,
        })
        .collect();

    for file in &report.files {
        if !file.path.starts_with(scope) {
            continue;
        }

        let category = classify_file(&file.path);

        if let Some(usage) = categories
            .iter_mut()
            .find(|usage| usage.category == category)
        {
            usage.file_count += 1;
            usage.logical_bytes += u128::from(file.size);
        }
    }

    categories
}

/// Build a normalized treemap from an existing scan.
///
/// Coordinates are expressed in the range 0.0 to 1.0.
/// Only direct children of the selected directory are
/// displayed. Directory sizes include their descendants.
pub fn build_treemap(
    report: &DirectoryReport,
    scope: impl AsRef<Path>,
    max_tiles: usize,
) -> io::Result<TreemapReport> {
    let scope = scope.as_ref();

    if max_tiles == 0 || max_tiles > MAX_TREEMAP_TILES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Invalid treemap tile limit",
        ));
    }

    if !scope.starts_with(&report.root) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Directory is outside the scan root",
        ));
    }

    let usage = report.directory_usage(scope).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::NotFound,
            "Directory is not present in the scan",
        )
    })?;

    let mut items = Vec::new();

    for directory in &report.directories {
        if directory.path == scope || directory.path.parent() != Some(scope) {
            continue;
        }

        items.push(TreemapItem {
            path: Some(directory.path.clone()),
            kind: TreemapKind::Directory,
            category: None,
            logical_bytes: directory.logical_bytes,
            entry_count: 1,
        });
    }

    for file in &report.files {
        if file.path.parent() != Some(scope) {
            continue;
        }

        items.push(TreemapItem {
            path: Some(file.path.clone()),
            kind: TreemapKind::File,
            category: Some(classify_file(&file.path)),
            logical_bytes: u128::from(file.size),
            entry_count: 1,
        });
    }

    let total_entries = items.len();

    let observed_bytes: u128 = items.iter().map(|item| item.logical_bytes).sum();

    if observed_bytes != usage.logical_bytes {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Inconsistent directory totals",
        ));
    }

    // Zero-byte entries cannot occupy meaningful chart area.
    items.retain(|item| item.logical_bytes > 0);

    let zero_size_entries = total_entries - items.len();

    items.sort_unstable_by(|a, b| {
        b.logical_bytes
            .cmp(&a.logical_bytes)
            .then_with(|| a.path.cmp(&b.path))
    });

    let mut grouped_entries = 0;

    if items.len() > max_tiles {
        let remaining = items.split_off(max_tiles - 1);

        grouped_entries = remaining.len();

        items.push(TreemapItem {
            path: None,
            kind: TreemapKind::Other,
            category: None,
            logical_bytes: remaining.iter().map(|item| item.logical_bytes).sum(),
            entry_count: grouped_entries,
        });
    }

    let mut tiles = Vec::with_capacity(items.len());

    layout(
        &items,
        TreemapRect {
            x: 0.0,
            y: 0.0,
            width: 1.0,
            height: 1.0,
        },
        &mut tiles,
    );

    Ok(TreemapReport {
        root: scope.to_path_buf(),
        complete: report.complete,
        logical_bytes: usage.logical_bytes,
        total_entries,
        zero_size_entries,
        grouped_entries,
        categories: scoped_categories(report, scope),
        tiles,
    })
}
