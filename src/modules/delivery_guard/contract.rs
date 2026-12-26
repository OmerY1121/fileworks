use crate::core::archive::validate_entry_path;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::io;

const CONTRACT_VERSION: u32 = 1;
const MAX_CONTRACT_BYTES: usize = 2 * 1024 * 1024;
pub(super) const MAX_ENTRIES: usize = 4096;
const MAX_PATH_DEPTH: usize = 32;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DeliveryMapping {
    pub source: String,
    pub output: String,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FindingPolicy {
    #[default]
    RequireAcknowledgement,
    Block,
}

/// A versioned, portable plan. Roots are supplied locally at review time.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DeliveryContract {
    version: u32,
    mappings: Vec<DeliveryMapping>,
    exclusions: Vec<String>,
    finding_policy: FindingPolicy,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ContractDocument {
    version: u32,
    mappings: Vec<DeliveryMapping>,
    exclusions: Vec<String>,
    finding_policy: FindingPolicy,
}

impl DeliveryContract {
    pub fn new(
        mappings: Vec<DeliveryMapping>,
        exclusions: Vec<String>,
        finding_policy: FindingPolicy,
    ) -> io::Result<Self> {
        if mappings.is_empty() || mappings.len().saturating_add(exclusions.len()) > MAX_ENTRIES {
            return Err(invalid("Delivery entry count is out of range"));
        }
        let path_bytes = mappings
            .iter()
            .flat_map(|entry| [&entry.source, &entry.output])
            .chain(&exclusions)
            .fold(0usize, |total, path| total.saturating_add(path.len()));
        if path_bytes > MAX_CONTRACT_BYTES {
            return Err(invalid("Delivery contract exceeds the document limit"));
        }

        let mut sources = HashSet::new();
        let mut outputs = HashMap::new();
        for mapping in &mappings {
            validate_path(&mapping.source)?;
            validate_path(&mapping.output)?;
            if !sources.insert(mapping.source.as_str()) {
                return Err(invalid("Duplicate delivery source"));
            }
            register_output(&mut outputs, &mapping.output)?;
        }
        let mut excluded = HashSet::new();
        for path in &exclusions {
            validate_path(path)?;
            if !sources.contains(path.as_str()) || !excluded.insert(path.as_str()) {
                return Err(invalid("Exclusions must uniquely name mapped sources"));
            }
        }
        if excluded.len() == sources.len() {
            return Err(invalid("The contract excludes every source"));
        }

        let result = Self {
            version: CONTRACT_VERSION,
            mappings,
            exclusions,
            finding_policy,
        };
        result.to_json()?;
        Ok(result)
    }

    pub fn from_json(bytes: &[u8]) -> io::Result<Self> {
        if bytes.len() > MAX_CONTRACT_BYTES {
            return Err(invalid("Delivery contract exceeds the document limit"));
        }
        let doc: ContractDocument = serde_json::from_slice(bytes)?;
        if doc.version != CONTRACT_VERSION {
            return Err(invalid("Unsupported delivery contract version"));
        }
        Self::new(doc.mappings, doc.exclusions, doc.finding_policy)
    }

    pub fn to_json(&self) -> io::Result<Vec<u8>> {
        let bytes = serde_json::to_vec(self)?;
        if bytes.len() > MAX_CONTRACT_BYTES {
            return Err(invalid("Delivery contract exceeds the document limit"));
        }
        Ok(bytes)
    }

    pub fn mappings(&self) -> &[DeliveryMapping] {
        &self.mappings
    }

    pub fn exclusions(&self) -> &[String] {
        &self.exclusions
    }

    pub fn finding_policy(&self) -> FindingPolicy {
        self.finding_policy
    }
}

pub(super) fn validate_path(path: &str) -> io::Result<()> {
    if path.split('/').count() > MAX_PATH_DEPTH {
        return Err(invalid("Delivery path exceeds the directory depth limit"));
    }
    validate_entry_path(path, false)?;
    Ok(())
}

pub(super) fn register_output<'a>(
    seen: &mut HashMap<String, (&'a str, bool)>,
    output: &'a str,
) -> io::Result<()> {
    for (end, is_file) in output
        .match_indices('/')
        .map(|(end, _)| (end, false))
        .chain(std::iter::once((output.len(), true)))
    {
        let prefix = &output[..end];
        let key = prefix.to_uppercase();
        if let Some(&(name, existing_file)) = seen.get(&key) {
            if is_file || existing_file || name != prefix {
                return Err(invalid("Colliding delivery output paths"));
            }
        } else {
            seen.insert(key, (prefix, is_file));
        }
    }
    Ok(())
}

pub(super) fn invalid(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}
