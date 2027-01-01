use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use vmux_flag::flag::{Configuration, ValidConfiguration};
use vmux_flag::serde_map::UniqueMap;
use vmux_flag::snapshot::WireFlag;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Capabilities {
    pub edit: bool,
    pub review: bool,
    pub publish: bool,
    #[serde(default)]
    pub audit: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "WireSnapshot<F>")]
#[serde(bound(serialize = "F: Serialize", deserialize = "F: Deserialize<'de>"))]
pub struct Snapshot<F = Configuration> {
    pub schema_version: u32,
    pub environment: String,
    pub revision: u64,
    pub capabilities: Capabilities,
    pub flags: BTreeMap<String, F>,
    pub draft: Option<Draft<F>>,
    pub history: Vec<Publication<F>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
#[serde(bound(deserialize = "F: Deserialize<'de>"))]
struct WireSnapshot<F> {
    schema_version: u32,
    environment: String,
    revision: u64,
    capabilities: Capabilities,
    flags: UniqueMap<String, F>,
    draft: Option<Draft<F>>,
    history: Vec<Publication<F>>,
}

impl<F> From<WireSnapshot<F>> for Snapshot<F> {
    fn from(wire: WireSnapshot<F>) -> Self {
        Self {
            schema_version: wire.schema_version,
            environment: wire.environment,
            revision: wire.revision,
            capabilities: wire.capabilities,
            flags: wire.flags.0,
            draft: wire.draft,
            history: wire.history,
        }
    }
}

struct ValidFlags;

impl TryFrom<&BTreeMap<String, Configuration>> for ValidFlags {
    type Error = ();

    fn try_from(flags: &BTreeMap<String, Configuration>) -> Result<Self, Self::Error> {
        if flags.len() > 128 {
            return Err(());
        }
        for (key, configuration) in flags {
            if key.is_empty()
                || key.len() > 128
                || !key.bytes().all(|byte| {
                    byte.is_ascii_lowercase() || byte.is_ascii_digit() || b"._-".contains(&byte)
                })
            {
                return Err(());
            }
            if ValidConfiguration::try_from(configuration).is_err() {
                return Err(());
            }
        }
        Ok(Self)
    }
}

impl TryFrom<(&[u8], &str)> for Snapshot {
    type Error = String;

    fn try_from((bytes, environment): (&[u8], &str)) -> Result<Self, Self::Error> {
        if bytes.len() > 2 * 1024 * 1024 {
            return Err("administration response exceeds 2 MiB".into());
        }
        let wire: Snapshot<WireFlag> =
            serde_json::from_slice(bytes).map_err(|error| error.to_string())?;
        let snapshot = Self::try_from(wire)?;
        if !matches!(snapshot.schema_version, 1 | 2)
            || snapshot.environment != environment
            || snapshot.revision == 0
            || snapshot.history.len() > 128
            || ValidFlags::try_from(&snapshot.flags).is_err()
        {
            return Err("invalid administration snapshot".into());
        }
        if let Some(draft) = &snapshot.draft {
            let valid_id = !draft.id.is_empty()
                && draft.id.len() <= 128
                && !matches!(draft.id.as_str(), "." | "..")
                && draft
                    .id
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'));
            if !valid_id
                || draft.revision == 0
                || draft.base_revision == 0
                || draft.base_revision > snapshot.revision
                || snapshot
                    .flags
                    .keys()
                    .any(|key| !draft.flags.contains_key(key))
                || ValidFlags::try_from(&draft.flags).is_err()
                || draft
                    .reviewed_revision
                    .is_some_and(|revision| revision != draft.revision)
            {
                return Err("invalid administration draft".into());
            }
        }
        let mut previous = 0;
        for entry in &snapshot.history {
            let valid_ids = [&entry.operation_id, &entry.draft_id]
                .into_iter()
                .all(|id| {
                    !id.is_empty()
                        && id.len() <= 128
                        && !matches!(id.as_str(), "." | "..")
                        && id.bytes().all(|byte| {
                            byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.')
                        })
                });
            if entry.revision <= previous
                || entry.revision > snapshot.revision
                || !valid_ids
                || entry.draft_revision == 0
                || entry.actor.is_empty()
                || entry.actor.len() > 128
                || ValidFlags::try_from(&entry.flags).is_err()
            {
                return Err("invalid administration history".into());
            }
            previous = entry.revision;
        }
        if snapshot.history.last().is_some_and(|entry| {
            entry.revision != snapshot.revision || entry.flags != snapshot.flags
        }) {
            return Err("administration history does not match the published snapshot".into());
        }
        Ok(snapshot)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "WireDraft<F>")]
#[serde(bound(serialize = "F: Serialize", deserialize = "F: Deserialize<'de>"))]
pub struct Draft<F = Configuration> {
    pub id: String,
    pub revision: u64,
    pub base_revision: u64,
    pub reviewed_revision: Option<u64>,
    pub flags: BTreeMap<String, F>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
#[serde(bound(deserialize = "F: Deserialize<'de>"))]
struct WireDraft<F> {
    id: String,
    revision: u64,
    base_revision: u64,
    reviewed_revision: Option<u64>,
    flags: UniqueMap<String, F>,
}

impl<F> From<WireDraft<F>> for Draft<F> {
    fn from(wire: WireDraft<F>) -> Self {
        Self {
            id: wire.id,
            revision: wire.revision,
            base_revision: wire.base_revision,
            reviewed_revision: wire.reviewed_revision,
            flags: wire.flags.0,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "WirePublication<F>")]
#[serde(bound(serialize = "F: Serialize", deserialize = "F: Deserialize<'de>"))]
pub struct Publication<F = Configuration> {
    pub operation_id: String,
    pub draft_id: String,
    pub draft_revision: u64,
    pub revision: u64,
    pub actor: String,
    pub created_at: u64,
    pub flags: BTreeMap<String, F>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
#[serde(bound(deserialize = "F: Deserialize<'de>"))]
struct WirePublication<F> {
    operation_id: String,
    draft_id: String,
    draft_revision: u64,
    revision: u64,
    actor: String,
    created_at: u64,
    flags: UniqueMap<String, F>,
}

impl<F> From<WirePublication<F>> for Publication<F> {
    fn from(wire: WirePublication<F>) -> Self {
        Self {
            operation_id: wire.operation_id,
            draft_id: wire.draft_id,
            draft_revision: wire.draft_revision,
            revision: wire.revision,
            actor: wire.actor,
            created_at: wire.created_at,
            flags: wire.flags.0,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(from = "WireSave<F>")]
#[derive(bevy_ecs::prelude::Component)]
#[component(immutable)]
#[serde(bound(serialize = "F: Serialize", deserialize = "F: Deserialize<'de>"))]
pub struct Save<F: Send + Sync + 'static = Configuration> {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub operation_id: String,
    pub draft_id: String,
    pub expected_revision: u64,
    pub base_revision: u64,
    pub changes: BTreeMap<String, F>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
#[serde(bound(deserialize = "F: Deserialize<'de>"))]
struct WireSave<F> {
    #[serde(default)]
    operation_id: String,
    draft_id: String,
    expected_revision: u64,
    base_revision: u64,
    changes: UniqueMap<String, F>,
}

impl<F: Send + Sync + 'static> From<WireSave<F>> for Save<F> {
    fn from(wire: WireSave<F>) -> Self {
        Self {
            operation_id: wire.operation_id,
            draft_id: wire.draft_id,
            expected_revision: wire.expected_revision,
            base_revision: wire.base_revision,
            changes: wire.changes.0,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[derive(bevy_ecs::prelude::Component)]
#[component(immutable)]
pub struct Review {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub operation_id: String,
    pub draft_id: String,
    pub expected_revision: u64,
    pub base_revision: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[derive(bevy_ecs::prelude::Component)]
#[component(immutable)]
pub struct Publish {
    pub operation_id: String,
    pub draft_id: String,
    pub expected_revision: u64,
    pub base_revision: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[derive(bevy_ecs::prelude::Component)]
#[component(immutable)]
pub struct Discard {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub operation_id: String,
    pub draft_id: String,
    pub expected_revision: u64,
}

impl TryFrom<Snapshot<WireFlag>> for Snapshot {
    type Error = String;

    fn try_from(wire: Snapshot<WireFlag>) -> Result<Self, Self::Error> {
        let schema = wire.schema_version;
        let mut flags = BTreeMap::new();
        for (key, value) in wire.flags {
            flags.insert(key, Configuration::try_from((schema, value))?);
        }
        let draft = match wire.draft {
            Some(draft) => {
                let mut draft_flags = BTreeMap::new();
                for (key, value) in draft.flags {
                    draft_flags.insert(key, Configuration::try_from((schema, value))?);
                }
                Some(Draft {
                    id: draft.id,
                    revision: draft.revision,
                    base_revision: draft.base_revision,
                    reviewed_revision: draft.reviewed_revision,
                    flags: draft_flags,
                })
            }
            None => None,
        };
        let mut history = Vec::new();
        for publication in wire.history {
            let mut publication_flags = BTreeMap::new();
            for (key, value) in publication.flags {
                publication_flags.insert(key, Configuration::try_from((schema, value))?);
            }
            history.push(Publication {
                operation_id: publication.operation_id,
                draft_id: publication.draft_id,
                draft_revision: publication.draft_revision,
                revision: publication.revision,
                actor: publication.actor,
                created_at: publication.created_at,
                flags: publication_flags,
            });
        }
        Ok(Self {
            schema_version: schema,
            environment: wire.environment,
            revision: wire.revision,
            capabilities: wire.capabilities,
            flags,
            draft,
            history,
        })
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[derive(bevy_ecs::prelude::Component)]
#[component(immutable)]
pub struct Rollback {
    pub operation_id: String,
    pub base_revision: u64,
    pub target_revision: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[derive(bevy_ecs::prelude::Component)]
#[component(immutable)]
pub struct ListAudit {
    pub before: Option<u64>,
    pub limit: u16,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AuditPage {
    pub environment: String,
    pub publications: Vec<Publication>,
    pub next: Option<u64>,
}

impl TryFrom<(&[u8], &str, &ListAudit)> for AuditPage {
    type Error = String;

    fn try_from(
        (bytes, environment, request): (&[u8], &str, &ListAudit),
    ) -> Result<Self, Self::Error> {
        if bytes.len() > 2 * 1024 * 1024 || request.limit == 0 || request.limit > 128 {
            return Err("invalid audit response bounds".into());
        }
        let page: Self = serde_json::from_slice(bytes).map_err(|error| error.to_string())?;
        if page.environment != environment || page.publications.len() > request.limit as usize {
            return Err("invalid audit environment or page size".into());
        }
        let mut previous = request.before;
        for entry in &page.publications {
            let valid_ids = [&entry.operation_id, &entry.draft_id]
                .into_iter()
                .all(|id| {
                    !id.is_empty()
                        && id.len() <= 128
                        && !matches!(id.as_str(), "." | "..")
                        && id.bytes().all(|byte| {
                            byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.')
                        })
                });
            if entry.revision == 0
                || previous.is_some_and(|revision| entry.revision >= revision)
                || !valid_ids
                || entry.draft_revision == 0
                || entry.actor.is_empty()
                || entry.actor.len() > 128
                || ValidFlags::try_from(&entry.flags).is_err()
            {
                return Err("invalid audit publication".into());
            }
            previous = Some(entry.revision);
        }
        if let Some(next) = page.next
            && (page.publications.len() != request.limit as usize
                || page
                    .publications
                    .last()
                    .is_none_or(|entry| entry.revision != next))
        {
            return Err("invalid audit continuation cursor".into());
        }
        Ok(page)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorKind {
    Invalid,
    Unauthenticated,
    Forbidden,
    Conflict,
    NotFound,
    Unavailable,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Refusal {
    pub kind: ErrorKind,
    pub message: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn administration_rejects_cross_environment_and_malformed_review() {
        let mut value = serde_json::json!({
            "schema_version": 1, "environment": "development", "revision": 3,
            "capabilities": { "edit": true, "review": true, "publish": true },
            "flags": {"account.cloud": false}, "draft": null, "history": []
        });
        let bytes = serde_json::to_vec(&value).unwrap();
        assert!(Snapshot::try_from((bytes.as_slice(), "development")).is_ok());
        assert!(Snapshot::try_from((bytes.as_slice(), "production")).is_err());
        value["draft"] = serde_json::json!({"id": "draft", "revision": 2, "base_revision": 3, "reviewed_revision": 1, "flags": {"account.cloud":true}});
        assert!(
            Snapshot::try_from((
                serde_json::to_vec(&value).unwrap().as_slice(),
                "development"
            ))
            .is_err()
        );
    }

    #[test]
    fn administration_refuses_history_that_rewinds_revision() {
        let value = serde_json::json!({
            "schema_version": 1, "environment": "development", "revision": 3,
            "capabilities": { "edit": false, "review": false, "publish": false },
            "flags": {}, "draft": null, "history": [
                {"operation_id":"a", "draft_id":"d", "draft_revision":1, "revision":3, "actor":"operator", "created_at":1, "flags":{}},
                {"operation_id":"b", "draft_id":"e", "draft_revision":1, "revision":2, "actor":"operator", "created_at":2, "flags":{}}
            ]
        });
        assert!(
            Snapshot::try_from((
                serde_json::to_vec(&value).unwrap().as_slice(),
                "development"
            ))
            .is_err()
        );
    }

    #[test]
    fn audit_decode_rejects_foreign_reordered_or_inconsistent_cursor_pages() {
        let request = ListAudit {
            before: Some(10),
            limit: 2,
        };
        let valid = serde_json::json!({"environment":"development","next":8,"publications":[
            {"operation_id":"nine","draft_id":"nine","draft_revision":1,"revision":9,"actor":"operator","created_at":1,"flags":{}},
            {"operation_id":"eight","draft_id":"eight","draft_revision":1,"revision":8,"actor":"operator","created_at":1,"flags":{}}
        ]});
        assert!(
            AuditPage::try_from((
                serde_json::to_vec(&valid).unwrap().as_slice(),
                "development",
                &request,
            ))
            .is_ok()
        );
        for fault in 0..5 {
            let mut value = valid.clone();
            match fault {
                0 => value["environment"] = serde_json::json!("foreign"),
                1 => value["publications"][1]["revision"] = serde_json::json!(9),
                2 => value["publications"][0]["revision"] = serde_json::json!(10),
                3 => value["next"] = serde_json::json!(7),
                4 => value["publications"][0]["actor"] = serde_json::json!(""),
                _ => unreachable!(),
            }
            assert!(
                AuditPage::try_from((
                    serde_json::to_vec(&value).unwrap().as_slice(),
                    "development",
                    &request,
                ))
                .is_err()
            );
        }
    }
}
