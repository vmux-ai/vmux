use std::collections::{BTreeMap, BTreeSet};

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use sha2::{Digest, Sha256};

use crate::FlagSet;
use crate::model::{
    CONTEXT_ACCOUNT_ID, CONTEXT_INSTALLATION_ID, FlagContext, FlagDefinition, FlagEnvOverrides,
    FlagEvaluated, FlagLocalOverrides, FlagSource, FlagState, FlagValue,
};
use crate::query::Flags;
use crate::requests::{FlagChanged, FlagExposure, RecordFlagExposureRequest};
use crate::rules::{
    AttributeCondition, CloudFlagRule, FlagCloudSnapshot, MatchOperator, RolloutRule,
};

pub(crate) struct FlagEvaluationPlugin;

impl Plugin for FlagEvaluationPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, recompute.in_set(FlagSet::Evaluate))
            .add_systems(Update, record_exposures.in_set(FlagSet::Notify));
    }
}

#[derive(SystemParam)]
struct FlagEvaluator<'w> {
    env: Res<'w, FlagEnvOverrides>,
    local: Res<'w, FlagLocalOverrides>,
    cloud: Res<'w, FlagCloudSnapshot>,
    context: Res<'w, FlagContext>,
}

impl FlagEvaluator<'_> {
    fn inputs_changed(&self) -> bool {
        self.env.is_changed()
            || self.local.is_changed()
            || self.cloud.is_changed()
            || self.context.is_changed()
    }

    fn evaluate_raw(&self, definition: &FlagDefinition) -> FlagState {
        let key = definition.key.0.as_str();
        let (value, source, variant) = if let Some(value) = self.env.0.get(key) {
            (value.clone(), FlagSource::Env, None)
        } else if let Some(value) = self.local.0.get(key) {
            (value.clone(), FlagSource::Local, None)
        } else if let Some(rule) = self.cloud.rules.get(key)
            && let Some((value, variant)) = self.evaluate_cloud(key, rule)
        {
            (value, FlagSource::Cloud, variant)
        } else {
            (definition.default.clone(), FlagSource::Default, None)
        };
        FlagState {
            enabled: bool::from(&value),
            value,
            source,
            variant,
        }
    }

    fn evaluate_cloud(
        &self,
        key: &str,
        rule: &CloudFlagRule,
    ) -> Option<(FlagValue, Option<String>)> {
        for targeting in &rule.targeting {
            if !targeting
                .conditions
                .iter()
                .all(|condition| self.condition_matches(condition))
            {
                continue;
            }
            if let Some(rollout) = &targeting.rollout {
                if self.rollout_matches(key, rollout) {
                    let variant = rollout
                        .variant
                        .clone()
                        .or_else(|| targeting.variant.clone());
                    return Some((rollout.value.clone(), variant));
                }
                continue;
            }
            return Some((targeting.value.clone(), targeting.variant.clone()));
        }
        if let Some(rollout) = &rule.rollout
            && self.rollout_matches(key, rollout)
        {
            return Some((rollout.value.clone(), rollout.variant.clone()));
        }
        rule.default_value
            .clone()
            .map(|value| (value, rule.default_variant.clone()))
    }

    fn condition_matches(&self, condition: &AttributeCondition) -> bool {
        let actual = self.context.attributes.get(&condition.attribute);
        match condition.operator {
            MatchOperator::Equals => actual.is_some_and(|v| condition.values.first() == Some(v)),
            MatchOperator::NotEquals => actual.is_none_or(|v| condition.values.first() != Some(v)),
            MatchOperator::In => actual.is_some_and(|v| condition.values.iter().any(|x| x == v)),
            MatchOperator::NotIn => actual.is_none_or(|v| condition.values.iter().all(|x| x != v)),
            MatchOperator::Contains => {
                actual.is_some_and(|v| condition.values.iter().any(|x| v.contains(x.as_str())))
            }
            MatchOperator::StartsWith => {
                actual.is_some_and(|v| condition.values.iter().any(|x| v.starts_with(x.as_str())))
            }
            MatchOperator::EndsWith => {
                actual.is_some_and(|v| condition.values.iter().any(|x| v.ends_with(x.as_str())))
            }
        }
    }

    fn rollout_matches(&self, key: &str, rollout: &RolloutRule) -> bool {
        if rollout.percentage == 0 {
            return false;
        }
        if rollout.percentage >= 100 {
            return true;
        }
        let subject = if !rollout.bucket_by.is_empty() {
            self.context.attributes.get(&rollout.bucket_by)
        } else {
            self.context
                .attributes
                .get(CONTEXT_ACCOUNT_ID)
                .or_else(|| self.context.attributes.get(CONTEXT_INSTALLATION_ID))
        };
        let Some(subject) = subject.filter(|value| !value.is_empty()) else {
            return false;
        };
        let digest = Sha256::digest(format!("{}:{key}:{subject}", rollout.salt));
        let raw = u32::from_be_bytes([digest[0], digest[1], digest[2], digest[3]]);
        (raw % 10_000) < u32::from(rollout.percentage) * 100
    }
}

fn recompute(
    evaluator: FlagEvaluator,
    mut flags: Query<(
        Entity,
        &FlagDefinition,
        &mut FlagState,
        Option<&FlagEvaluated>,
    )>,
    changed_defs: Query<(), Changed<FlagDefinition>>,
    mut changed: MessageWriter<FlagChanged>,
    mut commands: Commands,
) {
    let has_unevaluated = flags.iter().any(|(_, _, _, evaluated)| evaluated.is_none());
    if !evaluator.inputs_changed() && changed_defs.is_empty() && !has_unevaluated {
        return;
    }

    let mut raw: BTreeMap<String, (FlagState, Vec<String>)> = BTreeMap::new();
    for (_, definition, _, _) in &flags {
        let state = evaluator.evaluate_raw(definition);
        raw.insert(
            definition.key.0.clone(),
            (state, definition.requires.clone()),
        );
    }

    let mut resolved: BTreeMap<String, bool> = BTreeMap::new();
    let mut visiting: BTreeSet<String> = BTreeSet::new();
    for start_key in raw.keys() {
        if resolved.contains_key(start_key) {
            continue;
        }
        let mut stack: Vec<(String, usize)> = vec![(start_key.clone(), 0)];
        visiting.insert(start_key.clone());
        while let Some((current, next_dep)) = stack.pop() {
            let Some((raw_state, requires)) = raw.get(&current) else {
                visiting.remove(&current);
                resolved.insert(current, false);
                continue;
            };
            if !raw_state.enabled {
                visiting.remove(&current);
                resolved.insert(current, false);
                continue;
            }
            if next_dep >= requires.len() {
                visiting.remove(&current);
                resolved.insert(current, true);
                continue;
            }
            let dep = &requires[next_dep];
            if let Some(&dep_enabled) = resolved.get(dep) {
                if dep_enabled {
                    stack.push((current, next_dep + 1));
                } else {
                    visiting.remove(&current);
                    resolved.insert(current, false);
                }
            } else if visiting.contains(dep) || !raw.contains_key(dep) {
                visiting.remove(&current);
                resolved.insert(current, false);
            } else {
                stack.push((current, next_dep));
                visiting.insert(dep.clone());
                stack.push((dep.clone(), 0));
            }
        }
    }

    for (entity, definition, mut state, evaluated) in &mut flags {
        let Some((mut next_state, _)) = raw.remove(&definition.key.0) else {
            continue;
        };
        let effective_enabled = resolved.get(&definition.key.0).copied().unwrap_or(false);
        if !effective_enabled && next_state.enabled {
            next_state.enabled = false;
            next_state.variant = None;
            next_state.value = match next_state.value {
                FlagValue::Bool(_) => FlagValue::Bool(false),
                _ => definition.default.clone(),
            };
        }
        if evaluated.is_none() {
            *state = next_state;
            commands.entity(entity).insert(FlagEvaluated);
        } else if *state != next_state {
            let change = FlagChanged {
                key: definition.key.clone(),
                previous: state.value.clone(),
                current: next_state.value.clone(),
                source: next_state.source,
            };
            changed.write(change.clone());
            commands.trigger(change);
            *state = next_state;
        }
    }
}

fn record_exposures(
    mut requests: MessageReader<RecordFlagExposureRequest>,
    flags: Flags,
    mut writer: MessageWriter<FlagExposure>,
    mut commands: Commands,
) {
    for request in requests.read() {
        let Some(state) = flags.state(&request.key.0) else {
            continue;
        };
        let exposure = FlagExposure {
            key: request.key.clone(),
            variant: state.variant.clone(),
            source: state.source,
        };
        writer.write(exposure.clone());
        commands.trigger(exposure);
    }
}
