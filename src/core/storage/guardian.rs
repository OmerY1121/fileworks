use super::index::decode_path;
use super::passport::observe;
use super::{DuplicateCopy, PassportRecord, ScanCancellation};
use crate::core::identity::FileIdentity;
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::io;
use std::path::PathBuf;

pub const MAX_GUARDIAN_CANDIDATES: usize = 4096;

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
}

fn check_cancel(cancellation: &ScanCancellation) -> io::Result<()> {
    if cancellation.is_cancelled() {
        return Err(io::Error::other("Last copy check cancelled"));
    }

    Ok(())
}

/// Expected historical content, not merely a filename.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuardianContent {
    logical_bytes: u64,
    blake3: String,
}

impl GuardianContent {
    pub fn from_blake3(logical_bytes: u64, hash: &str) -> io::Result<Self> {
        if hash.len() != 64 || !hash.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err(invalid("Invalid BLAKE3 hash"));
        }

        Ok(Self {
            logical_bytes,
            blake3: hash.to_ascii_lowercase(),
        })
    }

    pub fn from_passport(record: &PassportRecord) -> io::Result<Self> {
        let observation = &record.latest.observation;

        Self::from_blake3(observation.metadata.logical_bytes, &observation.blake3)
    }
}

/// A path and its expected identity from a previous observation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuardianCandidate {
    pub path: PathBuf,
    pub expected_identity: FileIdentity,
}

impl GuardianCandidate {
    pub fn from_passport(record: &PassportRecord) -> io::Result<Self> {
        let observation = &record.latest.observation;

        Ok(Self {
            path: decode_path(observation.path_bytes.clone())?,
            expected_identity: observation.metadata.identity.clone(),
        })
    }

    pub fn from_duplicate_copy(copy: &DuplicateCopy) -> Vec<Self> {
        copy.paths
            .iter()
            .map(|path| Self {
                path: path.clone(),
                expected_identity: copy.identity.clone(),
            })
            .collect()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GuardianFileState {
    VerifiedSelected,
    VerifiedRetained,
    AliasOfSelectedIdentity,
    IdentityChanged,
    ContentChanged,
    UnavailableOrUnreadable,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuardianFinding {
    pub path: PathBuf,
    pub expected_identity: FileIdentity,
    pub selected: bool,
    pub state: GuardianFileState,
    pub detail: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GuardianStatus {
    NothingSelected,
    RetainedCopyVerified,
    BlockedNoVerifiedCopy,
    BlockedUnverifiedSelection,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuardianAssessment {
    pub status: GuardianStatus,
    pub findings: Vec<GuardianFinding>,
    pub selected_paths: usize,
    pub verified_selected_identities: usize,
    pub verified_remaining_identities: usize,
    pub unverified_selected_paths: usize,
}

impl GuardianAssessment {
    /// Advisory result only. Cleanup execution must
    /// perform another fresh validation.
    pub fn has_verified_retained_copy(&self) -> bool {
        self.status == GuardianStatus::RetainedCopyVerified
    }
}

/// Revalidate known file copies against expected content.
///
/// This function is read-only and does not authorize,
/// execute or guarantee the safety of a deletion.
///
/// An identity selected through any known hard-link path
/// is conservatively excluded from retained-copy totals.
pub fn assess_last_copy(
    content: &GuardianContent,
    candidates: &[GuardianCandidate],
    planned_removals: &[PathBuf],
    cancellation: &ScanCancellation,
) -> io::Result<GuardianAssessment> {
    check_cancel(cancellation)?;

    if candidates.is_empty()
        || candidates.len() > MAX_GUARDIAN_CANDIDATES
        || planned_removals.len() > MAX_GUARDIAN_CANDIDATES
    {
        return Err(invalid("Invalid number of files for the last copy check"));
    }

    let mut known: BTreeMap<PathBuf, FileIdentity> = BTreeMap::new();

    for candidate in candidates {
        check_cancel(cancellation)?;

        if !candidate.path.is_absolute() {
            return Err(invalid("The last copy check requires absolute paths"));
        }

        if known
            .get(&candidate.path)
            .is_some_and(|identity| identity != &candidate.expected_identity)
        {
            return Err(invalid("Conflicting identity for candidate path"));
        }

        known.insert(candidate.path.clone(), candidate.expected_identity.clone());
    }

    let selected: BTreeSet<PathBuf> = planned_removals.iter().cloned().collect();

    for path in &selected {
        if !known.contains_key(path) {
            return Err(invalid("Selected path is not a known candidate"));
        }
    }

    let selected_identities: HashSet<FileIdentity> = selected
        .iter()
        .filter_map(|path| known.get(path))
        .cloned()
        .collect();

    let mut findings = Vec::with_capacity(known.len());

    let mut verified_selected = HashSet::new();
    let mut verified_remaining = HashSet::new();
    let mut unverified_selected_paths = 0usize;

    for (path, expected_identity) in known {
        check_cancel(cancellation)?;

        let is_selected = selected.contains(&path);

        let (state, detail) = match observe(&path, cancellation) {
            Ok(current) => {
                if current.metadata.identity != expected_identity {
                    (GuardianFileState::IdentityChanged, None)
                } else if current.metadata.logical_bytes != content.logical_bytes
                    || current.blake3 != content.blake3
                {
                    (GuardianFileState::ContentChanged, None)
                } else if is_selected {
                    verified_selected.insert(expected_identity.clone());

                    (GuardianFileState::VerifiedSelected, None)
                } else if selected_identities.contains(&expected_identity) {
                    (GuardianFileState::AliasOfSelectedIdentity, None)
                } else {
                    verified_remaining.insert(expected_identity.clone());

                    (GuardianFileState::VerifiedRetained, None)
                }
            }

            Err(error) => {
                check_cancel(cancellation)?;

                (
                    GuardianFileState::UnavailableOrUnreadable,
                    Some(error.to_string()),
                )
            }
        };

        if is_selected && state != GuardianFileState::VerifiedSelected {
            unverified_selected_paths += 1;
        }

        findings.push(GuardianFinding {
            path,
            expected_identity,
            selected: is_selected,
            state,
            detail,
        });
    }

    check_cancel(cancellation)?;

    let status = if selected.is_empty() {
        GuardianStatus::NothingSelected
    } else if unverified_selected_paths != 0 {
        GuardianStatus::BlockedUnverifiedSelection
    } else if verified_remaining.is_empty() {
        GuardianStatus::BlockedNoVerifiedCopy
    } else {
        GuardianStatus::RetainedCopyVerified
    };

    Ok(GuardianAssessment {
        status,
        findings,
        selected_paths: selected.len(),
        verified_selected_identities: verified_selected.len(),
        verified_remaining_identities: verified_remaining.len(),
        unverified_selected_paths,
    })
}
