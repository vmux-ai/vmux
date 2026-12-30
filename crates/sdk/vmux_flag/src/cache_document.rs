use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::flag::{Assignment, ValidatedAssignment};
use crate::snapshot::{Document, ValidDocument};

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Envelope {
    pub(crate) schema_version: u32,
    pub(crate) sequence: u64,
    pub(crate) operation: Option<Uuid>,
    pub(crate) snapshots: Vec<SavedSnapshot>,
    pub(crate) retained: Vec<OffRecord>,
    #[serde(default)]
    pub(crate) assignments: Vec<Assignment>,
    #[serde(default)]
    pub(crate) clear: Option<ClearJournal>,
}

impl Default for Envelope {
    fn default() -> Self {
        Self {
            schema_version: 2,
            sequence: 0,
            operation: None,
            snapshots: Vec::new(),
            retained: Vec::new(),
            assignments: Vec::new(),
            clear: None,
        }
    }
}

struct ValidEnvelope;

impl TryFrom<&Envelope> for ValidEnvelope {
    type Error = String;

    fn try_from(envelope: &Envelope) -> Result<Self, Self::Error> {
        if !matches!(envelope.schema_version, 1 | 2)
            || envelope.snapshots.len() > 256
            || envelope.retained.len() > 2048
            || envelope.assignments.len() > 4096
        {
            return Err("unsupported or oversized feature cache".into());
        }
        if envelope.sequence == 0
            && (envelope.operation.is_some()
                || !envelope.snapshots.is_empty()
                || !envelope.retained.is_empty()
                || !envelope.assignments.is_empty())
        {
            return Err("nonempty feature cache needs a storage sequence".into());
        }
        if envelope.sequence > 0 && envelope.operation.is_none() {
            return Err("committed feature cache needs an operation identity".into());
        }
        if let Some(clear) = &envelope.clear {
            ValidClearJournal::try_from((
                clear,
                envelope.snapshots.as_slice(),
                envelope.retained.as_slice(),
            ))?;
        }
        let mut assignments = BTreeSet::new();
        for assignment in &envelope.assignments {
            ValidatedAssignment::try_from(assignment)?;
            let key = (
                &assignment.environment,
                &assignment.generation,
                &assignment.flag,
                <&str>::from(assignment.subject.kind),
                &assignment.subject.key,
            );
            if !assignments.insert(key) {
                return Err("duplicate experiment assignment".into());
            }
        }
        let mut snapshots = BTreeSet::new();
        for snapshot in &envelope.snapshots {
            let doc = &snapshot.document;
            if snapshot.identity.is_empty()
                || snapshot.identity.len() > 256
                || snapshot.identity.chars().any(char::is_control)
                || ValidDocument::try_from((doc, doc.environment.as_str(), doc.issued_at)).is_err()
                || !snapshots.insert((&doc.environment, &snapshot.identity))
            {
                return Err("invalid or duplicate cached snapshot partition".into());
            }
        }
        ValidRetainedRecords::try_from(envelope.retained.as_slice())?;
        Ok(Self)
    }
}

impl TryFrom<&[u8]> for Envelope {
    type Error = String;

    fn try_from(bytes: &[u8]) -> Result<Self, Self::Error> {
        if bytes.len() > 16 * 1024 * 1024 {
            return Err("feature cache exceeds 16 MiB".into());
        }
        let envelope: Self = serde_json::from_slice(bytes).map_err(|error| error.to_string())?;
        ValidEnvelope::try_from(&envelope)?;
        Ok(envelope)
    }
}

impl TryFrom<&Envelope> for Vec<u8> {
    type Error = String;

    fn try_from(envelope: &Envelope) -> Result<Self, Self::Error> {
        ValidEnvelope::try_from(envelope)?;
        let bytes = serde_json::to_vec(envelope).map_err(|error| error.to_string())?;
        if bytes.len() > 16 * 1024 * 1024 {
            return Err("feature cache exceeds 16 MiB".into());
        }
        Ok(bytes)
    }
}

struct ValidRetainedRecords;

impl TryFrom<&[OffRecord]> for ValidRetainedRecords {
    type Error = String;

    fn try_from(records: &[OffRecord]) -> Result<Self, Self::Error> {
        let mut seen = BTreeSet::new();
        for record in records {
            if record.environment.is_empty()
                || record.environment.len() > 64
                || record.installation.is_empty()
                || record.installation.len() > 256
                || record.flag.is_empty()
                || record.flag.len() > 128
                || !record.flag.bytes().all(|byte| {
                    byte.is_ascii_lowercase() || byte.is_ascii_digit() || b"._-".contains(&byte)
                })
                || record.revision == 0
                || !seen.insert((&record.environment, &record.installation, &record.flag))
            {
                return Err("invalid or duplicate retained disable".into());
            }
        }
        Ok(Self)
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ClearJournal {
    pub(crate) operation: Uuid,
    pub(crate) previous: OffRecord,
    pub(crate) revision: u64,
    pub(crate) admitted: bool,
}

struct ValidClearJournal;

impl TryFrom<(&ClearJournal, &[SavedSnapshot], &[OffRecord])> for ValidClearJournal {
    type Error = String;

    fn try_from(
        (journal, snapshots, retained): (&ClearJournal, &[SavedSnapshot], &[OffRecord]),
    ) -> Result<Self, Self::Error> {
        let valid_snapshot = snapshots.iter().any(|snapshot| {
            snapshot.document.environment == journal.previous.environment
                && snapshot.document.revision == journal.revision
        });
        let valid_retained = journal.admitted
            || retained.iter().any(|record| {
                record.environment == journal.previous.environment
                    && record.installation == journal.previous.installation
                    && record.flag == journal.previous.flag
                    && record.revision >= journal.previous.revision
            });
        if journal.operation.is_nil()
            || journal.revision <= journal.previous.revision
            || !valid_snapshot
            || !valid_retained
        {
            return Err("invalid retained-disable clear journal".into());
        }
        Ok(Self)
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SavedSnapshot {
    pub(crate) identity: String,
    pub(crate) document: Document,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct OffRecord {
    pub(crate) environment: String,
    pub(crate) installation: String,
    pub(crate) flag: String,
    pub(crate) revision: u64,
}
