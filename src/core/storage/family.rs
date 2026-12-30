use super::{
    GuardianCandidate, GuardianContent, IndexResult, PassportEvent, PassportRecord, PassportStore,
};
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::io;

pub const MAX_FAMILY_PASSPORTS: u32 = 4096;

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FamilyAssociation {
    pub source_id: String,
    pub copy_id: String,
    pub recorded_content_matches: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FamilyContentGroup {
    pub logical_bytes: u64,
    pub blake3: String,
    pub passport_ids: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileFamilyReport {
    pub focus_id: String,
    pub members: Vec<PassportRecord>,
    pub associations: Vec<FamilyAssociation>,
    pub content_groups: Vec<FamilyContentGroup>,
    pub focus_history: Vec<PassportEvent>,
    pub content_version_sequences: Vec<u32>,
}

fn same_content(first: &PassportRecord, second: &PassportRecord) -> bool {
    let first = &first.latest.observation;
    let second = &second.latest.observation;

    first.metadata.logical_bytes == second.metadata.logical_bytes && first.blake3 == second.blake3
}

impl FileFamilyReport {
    pub fn focus(&self) -> Option<&PassportRecord> {
        self.members
            .iter()
            .find(|record| record.id == self.focus_id)
    }

    /// Historical candidates only. Guardian must perform
    /// fresh identity and content validation before cleanup.
    pub fn guardian_candidates(&self) -> IndexResult<Vec<GuardianCandidate>> {
        let focus = self
            .focus()
            .ok_or_else(|| invalid("Missing selected file record"))?;

        self.members
            .iter()
            .filter(|record| same_content(record, focus))
            .map(GuardianCandidate::from_passport)
            .collect::<io::Result<Vec<_>>>()
            .map_err(Into::into)
    }
}

/// Build a family from explicit associations and matching
/// latest recorded content.
///
/// This function does not read, modify or remove user files.
/// Matching content does not establish historical ancestry.
pub fn build_file_family(
    store: &mut PassportStore,
    focus_id: &str,
    max_passports: u32,
) -> IndexResult<FileFamilyReport> {
    if !(1..=MAX_FAMILY_PASSPORTS).contains(&max_passports) {
        return Err(invalid("Invalid family inventory limit").into());
    }

    let (records, history) = store.family_snapshot(focus_id, max_passports)?;

    let mut by_id = HashMap::new();
    let mut identities = HashSet::new();

    let mut by_content: BTreeMap<(u64, String), Vec<usize>> = BTreeMap::new();

    for (index, record) in records.iter().enumerate() {
        let observation = &record.latest.observation;

        if by_id.insert(record.id.clone(), index).is_some()
            || !identities.insert(observation.metadata.identity.clone())
        {
            return Err(invalid("Conflicting file record identities").into());
        }

        GuardianContent::from_blake3(observation.metadata.logical_bytes, &observation.blake3)?;

        by_content
            .entry((
                observation.metadata.logical_bytes,
                observation.blake3.clone(),
            ))
            .or_default()
            .push(index);
    }

    let focus = *by_id
        .get(focus_id)
        .ok_or_else(|| invalid("Unknown selected file record"))?;

    let mut neighbors = vec![Vec::new(); records.len()];

    let mut association_edges = Vec::new();

    for (target, record) in records.iter().enumerate() {
        let Some(source_id) = &record.associated_source else {
            continue;
        };

        let source = *by_id
            .get(source_id)
            .ok_or_else(|| invalid("Missing associated file record"))?;

        if source == target {
            return Err(invalid("File record cannot reference itself").into());
        }

        neighbors[source].push(target);
        neighbors[target].push(source);

        association_edges.push((source, target));
    }

    // Connect matching-content groups through one anchor.
    // Avoid creating an edge for every possible file pair.
    for group in by_content.values() {
        if let Some((&first, rest)) = group.split_first() {
            for &index in rest {
                neighbors[first].push(index);
                neighbors[index].push(first);
            }
        }
    }

    // Iterative traversal avoids recursive stack growth.
    let mut visited = vec![false; records.len()];
    let mut pending = VecDeque::from([focus]);

    visited[focus] = true;

    while let Some(index) = pending.pop_front() {
        for &neighbor in &neighbors[index] {
            if !visited[neighbor] {
                visited[neighbor] = true;
                pending.push_back(neighbor);
            }
        }
    }

    let members = records
        .iter()
        .enumerate()
        .filter(|(index, _)| visited[*index])
        .map(|(_, record)| record.clone())
        .collect();

    let associations = association_edges
        .into_iter()
        .filter(|(source, target)| visited[*source] && visited[*target])
        .map(|(source, target)| FamilyAssociation {
            source_id: records[source].id.clone(),
            copy_id: records[target].id.clone(),
            recorded_content_matches: same_content(&records[source], &records[target]),
        })
        .collect();

    let content_groups = by_content
        .into_iter()
        .filter(|(_, indices)| indices.len() >= 2 && visited[indices[0]])
        .map(|((logical_bytes, blake3), indices)| FamilyContentGroup {
            logical_bytes,
            blake3,
            passport_ids: indices
                .into_iter()
                .map(|index| records[index].id.clone())
                .collect(),
        })
        .collect();

    // Metadata-only and path-only observations are not
    // counted as new content versions.
    let content_version_sequences = history
        .iter()
        .filter(|event| event.initial || event.content_changed)
        .map(|event| event.sequence)
        .collect();

    Ok(FileFamilyReport {
        focus_id: focus_id.to_owned(),
        members,
        associations,
        content_groups,
        focus_history: history,
        content_version_sequences,
    })
}
