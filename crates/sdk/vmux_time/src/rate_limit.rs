use std::collections::HashMap;
use std::hash::Hash;
use std::marker::PhantomData;
use std::time::Duration;

use bevy_app::{App, Last, Plugin};
use bevy_ecs::prelude::*;

use crate::{Clock, Instant, TimePlugin};

pub struct RateLimitPlugin<K: Eq + Hash + Send + Sync + 'static>(PhantomData<fn() -> K>);

impl<K: Eq + Hash + Send + Sync + 'static> Default for RateLimitPlugin<K> {
    fn default() -> Self {
        Self(PhantomData)
    }
}

impl<K: Eq + Hash + Send + Sync + 'static> Plugin for RateLimitPlugin<K> {
    fn build(&self, app: &mut App) {
        if app.world().contains_resource::<Registered<K>>() {
            return;
        }
        app.insert_resource(Registered::<K>(PhantomData))
            .add_systems(Last, prune::<K>);
    }

    fn finish(&self, app: &mut App) {
        assert!(
            app.is_plugin_added::<TimePlugin>(),
            "RateLimitPlugin requires TimePlugin"
        );
    }

    fn is_unique(&self) -> bool {
        false
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RateLimitPolicy {
    pub burst: u32,
    pub refill_per_interval: u32,
    pub interval: Duration,
    pub max_entries: usize,
}

impl RateLimitPolicy {
    pub const DEFAULT_MAX_ENTRIES: usize = 10_000;
}

impl From<(u32, u32)> for RateLimitPolicy {
    fn from((burst, per_second): (u32, u32)) -> Self {
        Self {
            burst,
            refill_per_interval: per_second,
            interval: Duration::from_secs(1),
            max_entries: Self::DEFAULT_MAX_ENTRIES,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RateLimitDecision {
    pub allowed: bool,
    pub retry_after: Duration,
}

impl Default for RateLimitDecision {
    fn default() -> Self {
        Self {
            allowed: true,
            retry_after: Duration::ZERO,
        }
    }
}

impl From<Duration> for RateLimitDecision {
    fn from(retry_after: Duration) -> Self {
        Self {
            allowed: false,
            retry_after,
        }
    }
}

impl From<(Bucket, u32, RateLimitPolicy)> for RateLimitDecision {
    fn from((bucket, cost, policy): (Bucket, u32, RateLimitPolicy)) -> Self {
        if bucket.tokens >= cost {
            return Self::default();
        }
        if cost > policy.burst || policy.refill_per_interval == 0 {
            return Self::from(Duration::MAX);
        }
        let interval_nanos = policy.interval.as_nanos();
        if interval_nanos == 0 {
            return Self::from(Duration::ZERO);
        }
        let deficit = u128::from(cost - bucket.tokens);
        let needed_units = deficit
            .saturating_mul(interval_nanos)
            .saturating_sub(bucket.remainder);
        let wait_nanos = needed_units.div_ceil(u128::from(policy.refill_per_interval));
        let secs = wait_nanos / 1_000_000_000;
        let retry_after = if secs > u128::from(u64::MAX) {
            Duration::MAX
        } else {
            Duration::new(secs as u64, (wait_nanos % 1_000_000_000) as u32)
        };
        Self::from(retry_after)
    }
}

#[derive(Component, Clone, Debug)]
pub struct RateLimiter<K: Eq + Hash + Send + Sync + 'static> {
    pub policy: RateLimitPolicy,
    buckets: HashMap<K, Bucket>,
}

impl<K: Eq + Hash + Send + Sync + 'static> From<RateLimitPolicy> for RateLimiter<K> {
    fn from(policy: RateLimitPolicy) -> Self {
        Self {
            policy,
            buckets: HashMap::new(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RateLimitBucketCount(pub usize);

impl<K: Eq + Hash + Send + Sync + 'static> From<&RateLimiter<K>> for RateLimitBucketCount {
    fn from(limiter: &RateLimiter<K>) -> Self {
        Self(limiter.buckets.len())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RateLimitPolicyApplied;

impl<K: Eq + Hash + Send + Sync + 'static> From<(&mut RateLimiter<K>, RateLimitPolicy)>
    for RateLimitPolicyApplied
{
    fn from((limiter, policy): (&mut RateLimiter<K>, RateLimitPolicy)) -> Self {
        limiter.policy = policy;
        if policy.max_entries == 0 {
            limiter.buckets.clear();
            return Self;
        }
        let interval_nanos = policy.interval.as_nanos();
        for bucket in limiter.buckets.values_mut() {
            bucket.tokens = bucket.tokens.min(policy.burst);
            bucket.remainder = if interval_nanos == 0 || bucket.tokens >= policy.burst {
                0
            } else {
                bucket.remainder.min(interval_nanos - 1)
            };
        }
        Self
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RateLimitCleared;

impl<K: Eq + Hash + Send + Sync + 'static> From<&mut RateLimiter<K>> for RateLimitCleared {
    fn from(limiter: &mut RateLimiter<K>) -> Self {
        limiter.buckets.clear();
        Self
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RateLimitIdleEvicted;

impl<K: Eq + Hash + Send + Sync + 'static> From<(&mut RateLimiter<K>, Instant)>
    for RateLimitIdleEvicted
{
    fn from((limiter, now): (&mut RateLimiter<K>, Instant)) -> Self {
        if !limiter.buckets.is_empty() {
            let policy = limiter.policy;
            limiter
                .buckets
                .retain(|_, b| Bucket::from((*b, now, policy)).tokens < policy.burst);
        }
        Self
    }
}

impl<K: Eq + Hash + Send + Sync + 'static> From<(&RateLimiter<K>, Instant, &K, u32)>
    for RateLimitDecision
{
    fn from((limiter, now, key, cost): (&RateLimiter<K>, Instant, &K, u32)) -> Self {
        let policy = limiter.policy;
        if cost == 0 || policy.max_entries == 0 {
            return Self::default();
        }
        if cost > policy.burst {
            return Self::from(Duration::MAX);
        }
        if policy.interval.is_zero() && policy.refill_per_interval > 0 {
            return Self::default();
        }
        let Some(bucket) = limiter.buckets.get(key) else {
            return Self::default();
        };
        let snapshot = Bucket::from((*bucket, now, policy));
        Self::from((snapshot, cost, policy))
    }
}

impl<K: Eq + Hash + Send + Sync + 'static> From<(&RateLimiter<K>, Instant, &K)>
    for RateLimitDecision
{
    fn from((limiter, now, key): (&RateLimiter<K>, Instant, &K)) -> Self {
        Self::from((limiter, now, key, 1))
    }
}

impl<K: Eq + Hash + Send + Sync + 'static> From<(&mut RateLimiter<K>, Instant, K, u32)>
    for RateLimitDecision
{
    fn from((limiter, now, key, cost): (&mut RateLimiter<K>, Instant, K, u32)) -> Self {
        let policy = limiter.policy;
        if cost == 0 || policy.max_entries == 0 {
            return Self::default();
        }
        if cost > policy.burst {
            return Self::from(Duration::MAX);
        }
        if policy.interval.is_zero() && policy.refill_per_interval > 0 {
            return Self::default();
        }
        if let Some(bucket) = limiter.buckets.get_mut(&key) {
            *bucket = Bucket::from((*bucket, now, policy));
            if bucket.tokens >= cost {
                bucket.tokens -= cost;
                return Self::default();
            }
            return Self::from((*bucket, cost, policy));
        }
        if limiter.buckets.len() >= policy.max_entries {
            limiter
                .buckets
                .retain(|_, b| Bucket::from((*b, now, policy)).tokens < policy.burst);
            if limiter.buckets.len() >= policy.max_entries {
                return Self::default();
            }
        }
        let tokens = policy.burst - cost;
        limiter.buckets.insert(
            key,
            Bucket {
                tokens,
                last_refill: now,
                remainder: 0,
            },
        );
        Self::default()
    }
}

impl<K: Eq + Hash + Send + Sync + 'static> From<(&mut RateLimiter<K>, Instant, K)>
    for RateLimitDecision
{
    fn from((limiter, now, key): (&mut RateLimiter<K>, Instant, K)) -> Self {
        Self::from((limiter, now, key, 1))
    }
}

#[derive(Resource)]
struct Registered<K: Send + Sync + 'static>(PhantomData<fn() -> K>);

#[derive(Clone, Copy, Debug)]
struct Bucket {
    tokens: u32,
    last_refill: Instant,
    remainder: u128,
}

impl From<(Bucket, Instant, RateLimitPolicy)> for Bucket {
    fn from((mut bucket, now, policy): (Bucket, Instant, RateLimitPolicy)) -> Self {
        if bucket.tokens >= policy.burst {
            bucket.tokens = policy.burst;
            bucket.remainder = 0;
            if now > bucket.last_refill {
                bucket.last_refill = now;
            }
            return bucket;
        }
        if policy.refill_per_interval == 0 {
            if now > bucket.last_refill {
                bucket.last_refill = now;
            }
            return bucket;
        }
        let interval_nanos = policy.interval.as_nanos();
        if interval_nanos == 0 {
            bucket.tokens = policy.burst;
            bucket.remainder = 0;
            if now > bucket.last_refill {
                bucket.last_refill = now;
            }
            return bucket;
        }
        let elapsed_nanos = now.saturating_duration_since(bucket.last_refill).as_nanos();
        if elapsed_nanos == 0 {
            return bucket;
        }
        let rate = u128::from(policy.refill_per_interval);
        let total = bucket
            .remainder
            .saturating_add(elapsed_nanos.saturating_mul(rate));
        let gained = total / interval_nanos;
        let missing = u128::from(policy.burst - bucket.tokens);
        if gained >= missing {
            bucket.tokens = policy.burst;
            bucket.remainder = 0;
        } else {
            bucket.tokens += gained as u32;
            bucket.remainder = total % interval_nanos;
        }
        bucket.last_refill = now;
        bucket
    }
}

fn prune<K: Eq + Hash + Send + Sync + 'static>(
    clock: Res<Clock>,
    mut limiters: Query<&mut RateLimiter<K>>,
) {
    let mut now = None;
    for mut limiter in &mut limiters {
        if limiter.buckets.is_empty() {
            continue;
        }
        let current = *now.get_or_insert_with(|| Instant::from(&*clock));
        let policy = limiter.policy;
        if limiter
            .buckets
            .values()
            .any(|bucket| Bucket::from((*bucket, current, policy)).tokens >= policy.burst)
        {
            limiter
                .buckets
                .retain(|_, bucket| Bucket::from((*bucket, current, policy)).tokens < policy.burst);
        }
    }
}

#[cfg(test)]
mod tests {
    use bevy_ecs::system::RunSystemOnce;

    use crate::ClockAdvanced;

    use super::*;

    fn setup<K: Eq + Hash + Send + Sync + 'static>(
        policy: RateLimitPolicy,
    ) -> (App, Clock, Entity) {
        let clock = Clock::from(1_000);
        let mut app = App::new();
        app.insert_resource(clock.clone())
            .add_plugins((TimePlugin, RateLimitPlugin::<K>::default()));
        let entity = app.world_mut().spawn(RateLimiter::<K>::from(policy)).id();
        (app, clock, entity)
    }

    fn check<K: Eq + Hash + Send + Sync + 'static>(
        app: &mut App,
        entity: Entity,
        key: K,
    ) -> RateLimitDecision {
        let mut key = Some(key);
        app.world_mut()
            .run_system_once(
                move |clock: Res<Clock>, mut limiters: Query<&mut RateLimiter<K>>| {
                    let Ok(mut limiter) = limiters.get_mut(entity) else {
                        return RateLimitDecision::default();
                    };
                    RateLimitDecision::from((
                        &mut *limiter,
                        Instant::from(&*clock),
                        key.take().unwrap(),
                    ))
                },
            )
            .unwrap()
    }

    fn check_cost<K: Eq + Hash + Send + Sync + 'static>(
        app: &mut App,
        entity: Entity,
        key: K,
        cost: u32,
    ) -> RateLimitDecision {
        let mut key = Some(key);
        app.world_mut()
            .run_system_once(
                move |clock: Res<Clock>, mut limiters: Query<&mut RateLimiter<K>>| {
                    let Ok(mut limiter) = limiters.get_mut(entity) else {
                        return RateLimitDecision::default();
                    };
                    RateLimitDecision::from((
                        &mut *limiter,
                        Instant::from(&*clock),
                        key.take().unwrap(),
                        cost,
                    ))
                },
            )
            .unwrap()
    }

    fn peek<K: Eq + Hash + Send + Sync + 'static>(
        app: &mut App,
        entity: Entity,
        key: K,
    ) -> RateLimitDecision {
        app.world_mut()
            .run_system_once(move |clock: Res<Clock>, limiters: Query<&RateLimiter<K>>| {
                let Ok(limiter) = limiters.get(entity) else {
                    return RateLimitDecision::default();
                };
                RateLimitDecision::from((limiter, Instant::from(&*clock), &key))
            })
            .unwrap()
    }

    fn tracked<K: Eq + Hash + Send + Sync + 'static>(app: &mut App, entity: Entity) -> usize {
        app.world_mut()
            .run_system_once(move |limiters: Query<&RateLimiter<K>>| {
                limiters
                    .get(entity)
                    .map_or(0, |limiter| RateLimitBucketCount::from(limiter).0)
            })
            .unwrap()
    }

    #[test]
    fn burst_exhaustion_and_deterministic_fractional_refill() {
        let (mut app, clock, entity) = setup::<&'static str>(RateLimitPolicy::from((2, 3)));

        assert_eq!(check(&mut app, entity, "a"), RateLimitDecision::default());
        assert_eq!(check(&mut app, entity, "a"), RateLimitDecision::default());
        let limited = check(&mut app, entity, "a");
        assert!(!limited.allowed);
        assert_eq!(limited.retry_after, Duration::from_nanos(333_333_334));

        for _ in 0..3 {
            let _ = ClockAdvanced::from((&clock, Duration::from_millis(100)));
            assert!(!peek(&mut app, entity, "a").allowed);
        }
        let _ = ClockAdvanced::from((&clock, Duration::from_nanos(33_333_333)));
        let almost = check(&mut app, entity, "a");
        assert!(!almost.allowed);
        assert_eq!(almost.retry_after, Duration::from_nanos(1));

        let _ = ClockAdvanced::from((&clock, Duration::from_nanos(1)));
        assert!(peek(&mut app, entity, "a").allowed);
        assert!(check(&mut app, entity, "a").allowed);
        assert!(!check(&mut app, entity, "a").allowed);

        let _ = ClockAdvanced::from((&clock, Duration::from_nanos(333_333_333)));
        assert!(check(&mut app, entity, "a").allowed);
        let _ = ClockAdvanced::from((&clock, Duration::from_nanos(333_333_333)));
        assert!(check(&mut app, entity, "a").allowed);
    }

    #[test]
    fn retry_after_reports_exact_remaining_wait_until_next_token() {
        let (mut app, clock, entity) = setup::<&'static str>(RateLimitPolicy {
            burst: 1,
            refill_per_interval: 60,
            interval: Duration::from_secs(60),
            max_entries: RateLimitPolicy::DEFAULT_MAX_ENTRIES,
        });

        assert!(check(&mut app, entity, "client").allowed);
        assert_eq!(
            check(&mut app, entity, "client"),
            RateLimitDecision::from(Duration::from_secs(1))
        );

        let _ = ClockAdvanced::from((&clock, Duration::from_millis(250)));
        assert_eq!(
            peek(&mut app, entity, "client"),
            RateLimitDecision::from(Duration::from_millis(750))
        );
        let _ = ClockAdvanced::from((&clock, Duration::from_millis(749)));
        assert_eq!(
            check(&mut app, entity, "client"),
            RateLimitDecision::from(Duration::from_millis(1))
        );
        let _ = ClockAdvanced::from((&clock, Duration::from_millis(1)));
        assert!(check(&mut app, entity, "client").allowed);
    }

    #[test]
    fn independent_keys_do_not_interfere() {
        let (mut app, clock, entity) = setup::<&'static str>(RateLimitPolicy::from((1, 1)));

        assert!(check(&mut app, entity, "alpha").allowed);
        assert!(!check(&mut app, entity, "alpha").allowed);
        assert!(check(&mut app, entity, "beta").allowed);
        assert!(!check(&mut app, entity, "beta").allowed);
        assert_eq!(tracked::<&'static str>(&mut app, entity), 2);

        let _ = ClockAdvanced::from((&clock, Duration::from_secs(1)));
        assert!(check(&mut app, entity, "alpha").allowed);
        assert!(peek(&mut app, entity, "beta").allowed);
    }

    #[test]
    fn max_entries_evicts_idle_buckets_first_then_fails_open() {
        let (mut app, clock, entity) = setup::<&'static str>(RateLimitPolicy {
            max_entries: 2,
            ..RateLimitPolicy::from((2, 2))
        });

        assert!(check(&mut app, entity, "k1").allowed);
        assert!(check(&mut app, entity, "k2").allowed);
        assert_eq!(tracked::<&'static str>(&mut app, entity), 2);

        assert!(check(&mut app, entity, "k3").allowed);
        assert_eq!(tracked::<&'static str>(&mut app, entity), 2);
        assert!(check(&mut app, entity, "k3").allowed);
        assert!(check(&mut app, entity, "k3").allowed);
        assert_eq!(tracked::<&'static str>(&mut app, entity), 2);

        let _ = ClockAdvanced::from((&clock, Duration::from_millis(500)));
        assert!(check(&mut app, entity, "k3").allowed);
        assert_eq!(tracked::<&'static str>(&mut app, entity), 1);
        assert!(check(&mut app, entity, "k3").allowed);
        assert!(!check(&mut app, entity, "k3").allowed);

        app.world_mut()
            .run_system_once(move |mut limiters: Query<&mut RateLimiter<&'static str>>| {
                if let Ok(mut limiter) = limiters.get_mut(entity) {
                    let _ = RateLimitPolicyApplied::from((
                        &mut *limiter,
                        RateLimitPolicy {
                            max_entries: 0,
                            ..RateLimitPolicy::from((2, 2))
                        },
                    ));
                }
            })
            .unwrap();
        assert_eq!(tracked::<&'static str>(&mut app, entity), 0);
        assert!(check(&mut app, entity, "k3").allowed);
        assert_eq!(tracked::<&'static str>(&mut app, entity), 0);
    }

    #[test]
    fn check_cost_handles_multi_token_requests_without_partial_consumption() {
        let (mut app, clock, entity) = setup::<&'static str>(RateLimitPolicy::from((5, 2)));

        assert_eq!(
            check_cost(&mut app, entity, "job", 6),
            RateLimitDecision::from(Duration::MAX)
        );
        assert_eq!(tracked::<&'static str>(&mut app, entity), 0);

        assert!(check_cost(&mut app, entity, "job", 3).allowed);
        let refused = check_cost(&mut app, entity, "job", 4);
        assert_eq!(refused, RateLimitDecision::from(Duration::from_secs(1)));

        assert!(check_cost(&mut app, entity, "job", 2).allowed);
        assert!(check_cost(&mut app, entity, "job", 0).allowed);
        assert_eq!(
            check_cost(&mut app, entity, "job", 1),
            RateLimitDecision::from(Duration::from_millis(500))
        );

        let _ = ClockAdvanced::from((&clock, Duration::from_secs(1)));
        assert!(check_cost(&mut app, entity, "job", 2).allowed);
    }

    #[test]
    fn zero_refill_enforces_fixed_burst_without_idle_eviction() {
        let (mut app, clock, entity) = setup::<&'static str>(RateLimitPolicy::from((2, 0)));

        assert!(check(&mut app, entity, "key").allowed);
        assert!(check(&mut app, entity, "key").allowed);
        assert_eq!(
            check(&mut app, entity, "key"),
            RateLimitDecision::from(Duration::MAX)
        );

        let _ = ClockAdvanced::from((&clock, Duration::from_secs(3600)));
        app.world_mut()
            .run_system_once(
                move |clock: Res<Clock>, mut limiters: Query<&mut RateLimiter<&'static str>>| {
                    if let Ok(mut limiter) = limiters.get_mut(entity) {
                        let _ = RateLimitIdleEvicted::from((&mut *limiter, Instant::from(&*clock)));
                    }
                },
            )
            .unwrap();
        assert_eq!(tracked::<&'static str>(&mut app, entity), 1);
        assert_eq!(
            check(&mut app, entity, "key"),
            RateLimitDecision::from(Duration::MAX)
        );

        app.world_mut()
            .run_system_once(move |mut limiters: Query<&mut RateLimiter<&'static str>>| {
                if let Ok(mut limiter) = limiters.get_mut(entity) {
                    let _ = RateLimitCleared::from(&mut *limiter);
                }
            })
            .unwrap();
        assert_eq!(tracked::<&'static str>(&mut app, entity), 0);
        assert!(check(&mut app, entity, "key").allowed);
    }

    #[test]
    fn plugin_is_idempotent_and_prunes_idle_buckets_automatically() {
        let clock = Clock::from(1_000);
        let mut app = App::new();
        app.insert_resource(clock.clone()).add_plugins((
            TimePlugin,
            RateLimitPlugin::<String>::default(),
            RateLimitPlugin::<String>::default(),
        ));

        let entity = app
            .world_mut()
            .spawn(RateLimiter::<String>::from(RateLimitPolicy::from((2, 1))))
            .id();

        assert!(check(&mut app, entity, "first".to_string()).allowed);
        assert!(check(&mut app, entity, "second".to_string()).allowed);
        assert!(check(&mut app, entity, "second".to_string()).allowed);
        assert_eq!(tracked::<String>(&mut app, entity), 2);

        app.update();
        assert_eq!(tracked::<String>(&mut app, entity), 2);

        let _ = ClockAdvanced::from((&clock, Duration::from_secs(1)));
        app.update();
        assert_eq!(tracked::<String>(&mut app, entity), 1);

        let _ = ClockAdvanced::from((&clock, Duration::from_secs(1)));
        app.update();
        assert_eq!(tracked::<String>(&mut app, entity), 0);
    }
}
