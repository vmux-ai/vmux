use std::collections::{BTreeMap, BTreeSet};

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use sha2::{Digest, Sha256};

use crate::FlagSet;
use crate::model::{
    CONTEXT_ACCOUNT_ID, CONTEXT_INSTALLATION_ID, Context, EnvOverrides, FlagEvaluated, FlagType,
    Index, LocalOverrides, Source, Spec, State, Value,
};
use crate::requests::{Exposure, RecordFlagExposureRequest, ValueChanged};
use crate::rules::{CloudSnapshot, MatchOperator};

pub(crate) struct FlagEvaluationPlugin;

impl Plugin for FlagEvaluationPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, recompute.in_set(FlagSet::Evaluate))
            .add_systems(Update, record_exposures.in_set(FlagSet::Notify));
    }
}

impl
    From<(
        &Spec,
        &EnvOverrides,
        &LocalOverrides,
        &CloudSnapshot,
        &Context,
    )> for State
{
    fn from(
        (definition, env, local, cloud, context): (
            &Spec,
            &EnvOverrides,
            &LocalOverrides,
            &CloudSnapshot,
            &Context,
        ),
    ) -> Self {
        let key = definition.key.0.as_str();
        let (value, source, variant) = if let Some(value) = env.0.get(key) {
            (value.clone(), Source::Env, None)
        } else if let Some(value) = local.0.get(key)
            && FlagType::from(value) == FlagType::from(&definition.default)
        {
            (value.clone(), Source::Local, None)
        } else if let Some(rule) = cloud.rules.get(key) {
            let rollout_matches = |salt: &str, bucket_by: &str, percentage: u8| {
                if percentage == 0 || percentage >= 100 {
                    return percentage >= 100;
                }
                let subject = if !bucket_by.is_empty() {
                    context.attributes.get(bucket_by)
                } else {
                    context
                        .attributes
                        .get(CONTEXT_ACCOUNT_ID)
                        .or_else(|| context.attributes.get(CONTEXT_INSTALLATION_ID))
                };
                let Some(subject) = subject.filter(|v| !v.is_empty()) else {
                    return false;
                };
                let digest = Sha256::digest(format!("{salt}:{key}:{subject}"));
                let raw = u32::from_be_bytes([digest[0], digest[1], digest[2], digest[3]]);
                (raw % 10_000) < u32::from(percentage) * 100
            };
            let mut matched = None;
            for targeting in &rule.targeting {
                let all_match = targeting.conditions.iter().all(|condition| {
                    let actual = context.attributes.get(&condition.attribute);
                    let values = &condition.values;
                    match condition.operator {
                        MatchOperator::Equals => actual.is_some_and(|v| values.first() == Some(v)),
                        MatchOperator::NotEquals => {
                            actual.is_none_or(|v| values.first() != Some(v))
                        }
                        MatchOperator::In => actual.is_some_and(|v| values.iter().any(|x| x == v)),
                        MatchOperator::NotIn => {
                            actual.is_none_or(|v| values.iter().all(|x| x != v))
                        }
                        MatchOperator::Contains => {
                            actual.is_some_and(|v| values.iter().any(|x| v.contains(x.as_str())))
                        }
                        MatchOperator::StartsWith => {
                            actual.is_some_and(|v| values.iter().any(|x| v.starts_with(x.as_str())))
                        }
                        MatchOperator::EndsWith => {
                            actual.is_some_and(|v| values.iter().any(|x| v.ends_with(x.as_str())))
                        }
                    }
                });
                if !all_match {
                    continue;
                }
                if let Some(rollout) = &targeting.rollout {
                    if rollout_matches(&rollout.salt, &rollout.bucket_by, rollout.percentage) {
                        let variant = rollout
                            .variant
                            .clone()
                            .or_else(|| targeting.variant.clone());
                        matched = Some((rollout.value.clone(), variant));
                        break;
                    }
                    continue;
                }
                matched = Some((targeting.value.clone(), targeting.variant.clone()));
                break;
            }
            if matched.is_none()
                && let Some(rollout) = &rule.rollout
                && rollout_matches(&rollout.salt, &rollout.bucket_by, rollout.percentage)
            {
                matched = Some((rollout.value.clone(), rollout.variant.clone()));
            }
            if matched.is_none() {
                matched = rule
                    .default_value
                    .clone()
                    .map(|value| (value, rule.default_variant.clone()));
            }
            match matched {
                Some((value, variant)) => (value, Source::Cloud, variant),
                None => (definition.default.clone(), Source::Default, None),
            }
        } else {
            (definition.default.clone(), Source::Default, None)
        };
        Self {
            enabled: bool::from(&value),
            value,
            source,
            variant,
        }
    }
}

fn recompute(
    env: Single<Ref<EnvOverrides>>,
    local: Single<Ref<LocalOverrides>>,
    cloud: Single<Ref<CloudSnapshot>>,
    context: Single<Ref<Context>>,
    mut flags: Query<(Entity, &Spec, &mut State, Option<&FlagEvaluated>)>,
    changed_defs: Query<(), Changed<Spec>>,
    mut commands: Commands,
) {
    let inputs_changed =
        env.is_changed() || local.is_changed() || cloud.is_changed() || context.is_changed();
    let has_unevaluated = flags.iter().any(|(_, _, _, evaluated)| evaluated.is_none());
    if !inputs_changed && changed_defs.is_empty() && !has_unevaluated {
        return;
    }

    let mut raw: BTreeMap<String, (State, Vec<String>)> = BTreeMap::new();
    for (_, definition, _, _) in &flags {
        let state = State::from((definition, &**env, &**local, &**cloud, &**context));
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
                Value::Bool(_) => Value::Bool(false),
                _ => definition.default.clone(),
            };
        }
        if evaluated.is_none() {
            *state = next_state;
            commands.entity(entity).insert(FlagEvaluated);
        } else if *state != next_state {
            let change = ValueChanged {
                key: definition.key.clone(),
                previous: state.value.clone(),
                current: next_state.value.clone(),
                source: next_state.source,
            };
            commands.write_message(change.clone());
            commands.trigger(change);
            *state = next_state;
        }
    }
}

fn record_exposures(
    mut requests: MessageReader<RecordFlagExposureRequest>,
    index: Option<Res<Index>>,
    states: Query<&State>,
    mut writer: MessageWriter<Exposure>,
    mut commands: Commands,
) {
    for request in requests.read() {
        let Some(state) = index
            .as_deref()
            .and_then(|index| index.0.get(&request.key.0).copied())
            .and_then(|entity| states.get(entity).ok())
        else {
            continue;
        };
        let exposure = Exposure {
            key: request.key.clone(),
            variant: state.variant.clone(),
            source: state.source,
        };
        writer.write(exposure.clone());
        commands.trigger(exposure);
    }
}
