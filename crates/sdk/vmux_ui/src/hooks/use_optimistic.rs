use std::collections::{HashMap, HashSet};
use std::hash::Hash;

use dioxus::core::{Runtime, ScopeId, current_scope_id};
use dioxus::prelude::*;

use crate::platform::Platform;

#[derive(Clone)]
struct Pending<V> {
    baseline: V,
    expected: V,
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

impl<K, V> OptimisticMap<K, V>
where
    K: Clone + Eq + Hash + 'static,
    V: Clone + PartialEq + 'static,
{
    pub fn value(self, key: &K, observed: &V) -> V {
        self.pending
            .read()
            .get(key)
            .map(|pending| pending.expected.clone())
            .unwrap_or_else(|| observed.clone())
    }

    pub fn set(self, key: K, baseline: V, expected: V) {
        self.set_many([(key, baseline, expected)]);
    }

    pub fn set_many(mut self, values: impl IntoIterator<Item = (K, V, V)>) {
        let values = values.into_iter().collect::<Vec<_>>();
        if values.is_empty() {
            return;
        }
        let generation = (self.generation)().wrapping_add(1).max(1);
        self.generation.set(generation);
        let mut keys = HashSet::with_capacity(values.len());
        {
            let mut pending = self.pending.write();
            for (key, baseline, expected) in values {
                let mut superseded = Vec::new();
                if let Some(previous) = pending.remove(&key) {
                    superseded = previous.superseded;
                    if !superseded.contains(&previous.expected) {
                        superseded.push(previous.expected);
                    }
                }
                if baseline == expected && superseded.is_empty() {
                    continue;
                }
                keys.insert(key.clone());
                pending.insert(
                    key,
                    Pending {
                        baseline,
                        expected,
                        superseded,
                        generation,
                    },
                );
            }
        }
        if keys.is_empty() {
            return;
        }
        let owner = self.owner;
        Runtime::current().spawn(owner, async move {
            Platform::sleep(10_000).await;
            if let Ok(mut pending) = self.pending.try_write() {
                pending
                    .retain(|key, pending| !keys.contains(key) || pending.generation != generation);
            }
        });
    }

    pub fn clear(mut self, key: &K) {
        self.pending.write().remove(key);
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
