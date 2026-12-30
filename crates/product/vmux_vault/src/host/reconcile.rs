use super::process::VaultWake;
use crate::storage::LocalEntry;
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::query::QueryFilter;
use bevy_tasks::{IoTaskPool, Task};
use std::collections::BTreeMap;
use std::path::PathBuf;
use vmux_ecs::JobWake;

mod commit;
mod intake;
mod resolution;
mod structured;

pub(super) struct ReconcilePlugin;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct ReconcileSet;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum ReconcilePhase {
    Intake,
    Structured,
    Resolution,
    Commit,
}

impl Plugin for ReconcilePlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (
                ReconcilePhase::Intake,
                ReconcilePhase::Structured,
                ReconcilePhase::Resolution,
                ReconcilePhase::Commit,
            )
                .chain()
                .in_set(ReconcileSet)
                .run_if(any_with_component::<ReconcileSession>),
        )
        .add_plugins((
            intake::IntakePlugin,
            structured::StructuredPlugin,
            resolution::ResolutionPlugin,
            commit::CommitPlugin,
        ));
    }
}

#[derive(Component)]
pub(super) struct ReconcileSession;

#[derive(Component)]
pub(super) struct ReconcileRoot(pub(super) PathBuf);

#[derive(Component)]
pub(super) struct ReconcileInputs {
    pub(super) baseline: BTreeMap<String, LocalEntry>,
    pub(super) local: BTreeMap<String, LocalEntry>,
    pub(super) remote: BTreeMap<String, LocalEntry>,
}

#[derive(Component, Clone, Copy, Default, Debug, PartialEq, Eq)]
pub(super) struct ReconcileCounts {
    pub(super) automatic_merges: usize,
    pub(super) conflict_copies: usize,
}

impl From<ReconcileCounts> for String {
    fn from(counts: ReconcileCounts) -> Self {
        if counts.conflict_copies > 0 {
            let noun = if counts.conflict_copies == 1 {
                "copy"
            } else {
                "copies"
            };
            return format!(
                "Vault synced with {} conflicted {noun}",
                counts.conflict_copies
            );
        }
        if counts.automatic_merges > 0 {
            let noun = if counts.automatic_merges == 1 {
                "merge"
            } else {
                "merges"
            };
            return format!(
                "Vault synced with {} automatic {noun}",
                counts.automatic_merges
            );
        }
        "Vault synced".to_string()
    }
}

#[derive(Component)]
pub(super) struct ReconcileDone(pub(super) Result<ReconcileCounts, String>);

#[derive(Component)]
pub(super) struct ReconcileRetire;

#[derive(Component)]
pub(super) struct ReconcileSpawning;

#[derive(Component)]
struct ReconcileMerging;

#[derive(Component)]
struct ReconcileMergeReady;

#[derive(QueryFilter)]
struct MergingReconcileSession {
    _session: With<ReconcileSession>,
    _merging: With<ReconcileMerging>,
}

#[derive(Component)]
struct ReconcileValidating;

#[derive(Component)]
struct ReconcileVerifying;

#[derive(Component)]
struct ReconcileApplying;

#[derive(Component)]
struct ReconcileCanceling;

#[derive(Component)]
struct ReconcileEntry;

#[derive(Component)]
struct RelativePath(String);

#[derive(Component)]
struct BaselineFile(Option<LocalEntry>);

#[derive(Component)]
struct CapturedLocal(Option<LocalEntry>);

#[derive(Component)]
struct RemoteFile(Option<LocalEntry>);

#[derive(Component)]
struct UnclassifiedEntry;

#[derive(Component)]
struct KeepLocalEntry;

#[derive(Component)]
struct ProposedMutation(Option<LocalEntry>);

#[derive(Component)]
struct AppliedMutation;

#[derive(Component)]
struct AutomaticMerge;

#[derive(Component)]
struct OpaqueConflict;

#[derive(Component)]
struct ConflictCopyEntry;

#[derive(Component)]
struct ConflictLabel(String);

#[derive(Component)]
struct HostnameTask(Task<String>);

impl<F: FnOnce() -> String + Send + 'static> From<(&VaultWake, Option<&JobWake>, F)>
    for HostnameTask
{
    fn from((wake, job_wake, work): (&VaultWake, Option<&JobWake>, F)) -> Self {
        let wake = wake.0.clone().or_else(|| job_wake.map(|w| w.0.clone()));
        Self(IoTaskPool::get().spawn(async move {
            let result = work();
            if let Some(wake) = wake {
                wake.wake();
            }
            result
        }))
    }
}

#[derive(Component)]
struct PendingUnionTextMerge;

#[derive(Component)]
struct PendingLocalTextMerge;

#[derive(Component)]
struct RequireValidRon;

#[derive(Component)]
struct TextMergeTask(Task<Result<Vec<u8>, String>>);

impl<F: FnOnce() -> Result<Vec<u8>, String> + Send + 'static>
    From<(&VaultWake, Option<&JobWake>, F)> for TextMergeTask
{
    fn from((wake, job_wake, work): (&VaultWake, Option<&JobWake>, F)) -> Self {
        let wake = wake.0.clone().or_else(|| job_wake.map(|w| w.0.clone()));
        Self(IoTaskPool::get().spawn(async move {
            let result = work();
            if let Some(wake) = wake {
                wake.wake();
            }
            result
        }))
    }
}

#[derive(Component)]
struct PendingRonMerge;

#[derive(Component)]
struct PendingTomlMerge;

#[derive(Component)]
struct PendingJsonMerge;

#[derive(Component)]
struct FieldRoot;

#[derive(Component)]
struct ParentField(Entity);

#[derive(Component)]
struct AwaitingChildren;

#[derive(Component)]
struct RonField {
    baseline: Option<ron::Value>,
    local: Option<ron::Value>,
    remote: Option<ron::Value>,
}

struct RonValueMatch<'a>(Option<&'a ron::Value>);

impl PartialEq for RonValueMatch<'_> {
    fn eq(&self, other: &Self) -> bool {
        let (Some(left), Some(right)) = (self.0, other.0) else {
            return self.0.is_none() && other.0.is_none();
        };
        let mut stack = vec![(left, right)];
        while let Some((left, right)) = stack.pop() {
            match (left, right) {
                (ron::Value::Map(left), ron::Value::Map(right)) => {
                    if left.len() != right.len() {
                        return false;
                    }
                    for (key, value) in left.iter() {
                        let Some(other) = right
                            .iter()
                            .find_map(|(candidate, value)| (candidate == key).then_some(value))
                        else {
                            return false;
                        };
                        stack.push((value, other));
                    }
                }
                (ron::Value::Seq(left), ron::Value::Seq(right)) => {
                    if left.len() != right.len() {
                        return false;
                    }
                    for (left, right) in left.iter().zip(right) {
                        stack.push((left, right));
                    }
                }
                (ron::Value::Option(left), ron::Value::Option(right)) => match (left, right) {
                    (Some(left), Some(right)) => stack.push((left, right)),
                    (None, None) => {}
                    _ => return false,
                },
                _ => {
                    if left != right {
                        return false;
                    }
                }
            }
        }
        true
    }
}

#[derive(Component)]
struct RonFieldKey(ron::Value);

#[derive(Component)]
struct ResolvedRon(Option<ron::Value>);

#[derive(Component)]
struct TomlField {
    baseline: Option<toml::Value>,
    local: Option<toml::Value>,
    remote: Option<toml::Value>,
}

#[derive(Component)]
struct TomlFieldKey(String);

#[derive(Component)]
struct ResolvedToml(Option<toml::Value>);

#[derive(Component)]
struct JsonField {
    baseline: Option<serde_json::Value>,
    local: Option<serde_json::Value>,
    remote: Option<serde_json::Value>,
}

#[derive(Component)]
struct JsonFieldKey(String);

#[derive(Component)]
struct ResolvedJson(Option<serde_json::Value>);

#[derive(Component)]
struct VerifyFingerprintsTask(Task<Result<(), String>>);

impl<F: FnOnce() -> Result<(), String> + Send + 'static> From<(&VaultWake, Option<&JobWake>, F)>
    for VerifyFingerprintsTask
{
    fn from((wake, job_wake, work): (&VaultWake, Option<&JobWake>, F)) -> Self {
        let wake = wake.0.clone().or_else(|| job_wake.map(|w| w.0.clone()));
        Self(IoTaskPool::get().spawn(async move {
            let result = work();
            if let Some(wake) = wake {
                wake.wake();
            }
            result
        }))
    }
}

#[derive(Component)]
struct ApplyMutationTask(Task<Result<(), String>>);

impl<F: FnOnce() -> Result<(), String> + Send + 'static> From<(&VaultWake, Option<&JobWake>, F)>
    for ApplyMutationTask
{
    fn from((wake, job_wake, work): (&VaultWake, Option<&JobWake>, F)) -> Self {
        let wake = wake.0.clone().or_else(|| job_wake.map(|w| w.0.clone()));
        Self(IoTaskPool::get().spawn(async move {
            let result = work();
            if let Some(wake) = wake {
                wake.wake();
            }
            result
        }))
    }
}
