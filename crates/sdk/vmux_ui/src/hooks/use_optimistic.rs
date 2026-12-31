use std::collections::HashMap;
use std::hash::Hash;

use dioxus::core::{Runtime, ScopeId, current_scope_id};
use dioxus::prelude::*;

use crate::platform::Platform;

#[derive(Clone)]
pub struct Pending<V> {
    baseline: V,
    pub expected: V,
    superseded: Vec<V>,
    generation: u64,
}

pub struct OptimisticMap<K: 'static, V: 'static> {
    pending: Signal<HashMap<K, Pending<V>>>,
    generation: Signal<u64>,
    owner: ScopeId,
}

impl<K: 'static, V: 'static> Clone for OptimisticMap<K, V> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<K: 'static, V: 'static> Copy for OptimisticMap<K, V> {}

impl<K, V> TryFrom<(OptimisticMap<K, V>, &K)> for Pending<V>
where
    K: Clone + Eq + Hash + 'static,
    V: Clone + PartialEq + 'static,
{
    type Error = ();

    fn try_from((map, key): (OptimisticMap<K, V>, &K)) -> Result<Self, ()> {
        map.pending.read().get(key).cloned().ok_or(())
    }
}

impl<K, V> From<(OptimisticMap<K, V>, K, V, V)> for OptimisticMap<K, V>
where
    K: Clone + Eq + Hash + 'static,
    V: Clone + PartialEq + 'static,
{
    fn from((mut map, key, baseline, expected): (OptimisticMap<K, V>, K, V, V)) -> Self {
        let generation = (map.generation)().wrapping_add(1).max(1);
        map.generation.set(generation);
        let inserted = {
            let mut pending = map.pending.write();
            let mut superseded = Vec::new();
            if let Some(previous) = pending.remove(&key) {
                superseded = previous.superseded;
                if !superseded.contains(&previous.expected) {
                    superseded.push(previous.expected);
                }
            }
            if baseline == expected && superseded.is_empty() {
                false
            } else {
                pending.insert(
                    key.clone(),
                    Pending {
                        baseline,
                        expected,
                        superseded,
                        generation,
                    },
                );
                true
            }
        };
        if !inserted {
            return map;
        }
        let owner = map.owner;
        Runtime::current().spawn(owner, async move {
            Platform::Sleep(10_000).await;
            if let Ok(mut pending) = map.pending.try_write() {
                pending.retain(|k, pending| k != &key || pending.generation != generation);
            }
        });
        map
    }
}

impl<K, V> From<(OptimisticMap<K, V>, &K)> for OptimisticMap<K, V>
where
    K: Clone + Eq + Hash + 'static,
    V: Clone + PartialEq + 'static,
{
    fn from((mut map, key): (OptimisticMap<K, V>, &K)) -> Self {
        map.pending.write().remove(key);
        map
    }
}

pub fn use_optimistic_map<K, V>(observed: HashMap<K, V>) -> OptimisticMap<K, V>
where
    K: Clone + Eq + Hash + 'static,
    V: Clone + PartialEq + 'static,
{
    let owner = use_hook(current_scope_id);
    let mut pending = use_signal(HashMap::<K, Pending<V>>::new);
    let generation = use_signal(|| 0u64);
    use_effect(use_reactive!(|observed| {
        pending.write().retain(|key, pending| {
            observed.get(key).is_some_and(|value| {
                value != &pending.expected
                    && (value == &pending.baseline || pending.superseded.contains(value))
            })
        });
    }));
    OptimisticMap {
        pending,
        generation,
        owner,
    }
}
