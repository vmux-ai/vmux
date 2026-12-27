use std::collections::BTreeMap;

use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_ecs::time::{CivilDateTime, EpochSecs, Utc};

use crate::cache::{Binding, RetireAssignments};
use crate::flag::{Assignment, Configuration, Context, Decision, Declaration, Value};
use crate::{Definition, DevelopmentOverride, FlagDeclarations, Now, OverridePolicy, Provider};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ContextEntry {
    pub attribute: String,
    pub value: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct InspectionEntry {
    pub key: String,
    pub scope: String,
    pub scope_kind: String,
    pub context_generation: u64,
    pub value_type: String,
    pub class: String,
    pub owner: String,
    pub expiry: String,
    pub lifecycle: String,
    pub default: String,
    pub effective: String,
    pub source: String,
    pub reason: String,
    pub variant: String,
    pub snapshot_revision: u64,
    pub valid_until: String,
    pub snapshot_age: u64,
    pub retained_revision: u64,
    pub local_override: String,
    pub context: Vec<ContextEntry>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AssignmentSummary {
    pub key: String,
    pub generation: String,
    pub subjects: u64,
    pub active: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OverrideError {
    Unavailable,
    InvalidValue,
    AssignmentUnavailable,
}

impl From<&Declaration> for InspectionEntry {
    fn from(declaration: &Declaration) -> Self {
        Self {
            key: declaration.key.clone(),
            value_type: format!("{:?}", declaration.value_type),
            class: format!("{:?}", declaration.class),
            owner: declaration.owner.clone(),
            expiry: declaration.expiry.clone().unwrap_or_default(),
            lifecycle: format!("{:?}", declaration.lifecycle),
            default: declaration.default.to_string(),
            effective: String::new(),
            source: "Default".into(),
            reason: "Unbound".into(),
            ..Default::default()
        }
    }
}

impl
    From<(
        &Declaration,
        Option<&Context>,
        Option<&Decision<Value>>,
        Option<&DevelopmentOverride>,
        u64,
    )> for InspectionEntry
{
    fn from(
        (declaration, context, decision, local_override, now): (
            &Declaration,
            Option<&Context>,
            Option<&Decision<Value>>,
            Option<&DevelopmentOverride>,
            u64,
        ),
    ) -> Self {
        let mut row = Self::from(declaration);
        if let Some(context) = context {
            row.scope = context.subject.key.clone();
            row.scope_kind = context.subject.kind.as_str().into();
            row.context_generation = context.generation;
            for (attribute, value) in &context.attributes {
                row.context.push(ContextEntry {
                    attribute: format!("{attribute:?}"),
                    value: value.to_string(),
                });
            }
        }
        if let Some(decision) = decision {
            row.effective = decision.value.to_string();
            row.variant = decision.details.variant.clone().unwrap_or_default();
            row.reason = format!("{:?}", decision.details.reason);
            row.source = format!("{:?}", decision.details.source);
            row.retained_revision = decision.details.retained_revision.unwrap_or(0);
            if let Some(snapshot) = &decision.details.snapshot {
                row.snapshot_revision = snapshot.revision;
                row.valid_until =
                    CivilDateTime::try_from(Utc(EpochSecs(snapshot.valid_until as i64)))
                        .map_or_else(|_| String::new(), |time| time.to_string());
                row.snapshot_age = now.saturating_sub(snapshot.issued_at);
            }
        } else {
            row.effective.clear();
            row.reason = "Unavailable".into();
        }
        if let Some(local_override) = local_override {
            row.local_override = local_override.0.to_string();
        }
        row
    }
}

#[derive(SystemParam)]
pub struct FlagInspection<'w, 's> {
    sources: Query<'w, 's, (Entity, &'static FlagDeclarations)>,
    evaluations: Query<
        'w,
        's,
        (
            Entity,
            &'static Definition,
            &'static ChildOf,
            Option<&'static Decision<Value>>,
            Option<&'static DevelopmentOverride>,
        ),
    >,
    contexts: Query<'w, 's, &'static Context>,
    providers: Query<'w, 's, &'static Name, With<Provider>>,
    policy: Query<'w, 's, &'static OverridePolicy>,
    now: Query<'w, 's, &'static Now>,
    environments: Query<'w, 's, (Entity, &'static Name, &'static Binding), With<Provider>>,
    assignments: Query<'w, 's, (&'static ChildOf, &'static Assignment)>,
    configurations: Query<'w, 's, (&'static Name, &'static ChildOf, &'static Configuration)>,
}

impl FlagInspection<'_, '_> {
    pub fn generations(&self, environment: &str) -> Vec<AssignmentSummary> {
        let mut rows = BTreeMap::<(String, String), AssignmentSummary>::new();
        for (provider, name, binding) in &self.environments {
            if name.as_str() != environment {
                continue;
            }
            for (parent, assignment) in &self.assignments {
                if parent.parent() != binding.store || assignment.environment != environment {
                    continue;
                }
                let row = rows
                    .entry((assignment.flag.clone(), assignment.generation.clone()))
                    .or_insert_with(|| AssignmentSummary {
                        key: assignment.flag.clone(),
                        generation: assignment.generation.clone(),
                        ..Default::default()
                    });
                row.subjects += 1;
                row.active |= self.configurations.iter().any(|(key, parent, config)| {
                    parent.parent() == provider
                        && key.as_str() == assignment.flag
                        && config.experiment_generation.as_deref() == Some(&assignment.generation)
                });
            }
        }
        rows.into_values().collect()
    }

    pub fn allows_overrides(&self) -> bool {
        self.policy.single().is_ok_and(|policy| policy.allowed)
    }

    pub fn rows(&self, environment: &str) -> Vec<InspectionEntry> {
        let now = self.now.single().map_or(0, |now| now.0);
        let mut rows = Vec::new();
        for (source, declarations) in &self.sources {
            for (index, declaration) in declarations.0.iter().enumerate() {
                let mut bound = false;
                for (_, definition, parent, decision, local_override) in &self.evaluations {
                    let Ok(provider) = self.providers.get(parent.parent()) else {
                        continue;
                    };
                    if definition.source != source
                        || definition.index != index
                        || provider.as_str() != environment
                    {
                        continue;
                    }
                    let context = self.contexts.get(definition.scope).ok();
                    rows.push(InspectionEntry::from((
                        declaration,
                        context,
                        decision,
                        local_override,
                        now,
                    )));
                    bound = true;
                }
                if !bound {
                    rows.push(InspectionEntry::from(declaration));
                }
            }
        }
        rows.sort_by(|left, right| (&left.key, &left.scope).cmp(&(&right.key, &right.scope)));
        rows
    }

    pub fn retire_assignments(
        &self,
        key: &str,
        environment: &str,
        generation: &str,
        commands: &mut Commands,
    ) -> Result<(), OverrideError> {
        if !self.allows_overrides()
            || !self.sources.iter().any(|(_, declarations)| {
                declarations
                    .0
                    .iter()
                    .any(|declaration| declaration.key == key)
            })
        {
            return Err(OverrideError::AssignmentUnavailable);
        }
        for (_, provider_env, binding) in &self.environments {
            if provider_env.as_str() != environment {
                continue;
            }
            commands.write_message(RetireAssignments {
                store: binding.store,
                environment: environment.to_string(),
                flag: key.to_string(),
                generation: generation.to_string(),
            });
        }
        Ok(())
    }
}

#[derive(SystemParam)]
pub struct OverrideTargets<'w, 's> {
    sources: Query<'w, 's, (Entity, &'static FlagDeclarations)>,
    evaluations: Query<
        'w,
        's,
        (
            Entity,
            &'static Definition,
            &'static ChildOf,
            Option<&'static Decision<Value>>,
            Option<&'static DevelopmentOverride>,
        ),
    >,
    contexts: Query<'w, 's, &'static Context>,
    providers: Query<'w, 's, &'static Name, With<Provider>>,
    policy: Query<'w, 's, &'static OverridePolicy>,
}

impl OverrideTargets<'_, '_> {
    pub fn resolve(
        &self,
        key: &str,
        environment: &str,
        scope: &str,
        generation: u64,
    ) -> Option<(Entity, &Declaration)> {
        if !self.policy.single().is_ok_and(|policy| policy.allowed) {
            return None;
        }
        let mut target = None;
        for (entity, definition, parent, _, _) in &self.evaluations {
            let Ok(context) = self.contexts.get(definition.scope) else {
                continue;
            };
            let Ok(provider) = self.providers.get(parent.parent()) else {
                continue;
            };
            if context.subject.key != scope
                || context.generation != generation
                || provider.as_str() != environment
            {
                continue;
            }
            let Ok((_, source)) = self.sources.get(definition.source) else {
                continue;
            };
            let Some(declaration) = source.0.get(definition.index).filter(|d| d.key == key) else {
                continue;
            };
            if target.replace((entity, declaration)).is_some() {
                return None;
            }
        }
        target
    }

    pub fn apply(
        &self,
        key: &str,
        environment: &str,
        scope: &str,
        generation: u64,
        raw_value: &str,
        commands: &mut Commands,
    ) -> Result<(), OverrideError> {
        let Some((target, declaration)) = self.resolve(key, environment, scope, generation) else {
            return Err(OverrideError::Unavailable);
        };
        let value = Value::try_from((declaration.value_type, raw_value))
            .map_err(|_| OverrideError::InvalidValue)?;
        commands.entity(target).insert(DevelopmentOverride(value));
        Ok(())
    }

    pub fn clear(
        &self,
        key: &str,
        environment: &str,
        scope: &str,
        generation: u64,
        commands: &mut Commands,
    ) -> Result<(), OverrideError> {
        let Some((target, _)) = self.resolve(key, environment, scope, generation) else {
            return Err(OverrideError::Unavailable);
        };
        commands.entity(target).remove::<DevelopmentOverride>();
        Ok(())
    }
}
