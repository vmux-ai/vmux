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
    burst: u32,
    refill_per_interval: u32,
    interval: Duration,
    max_entries: usize,
}

impl RateLimitPolicy {
    pub const DEFAULT_MAX_ENTRIES: usize = 10_000;

    pub const fn new(burst: u32, refill_per_interval: u32, interval: Duration) -> Self {
        Self {
            burst,
            refill_per_interval,
            interval,
            max_entries: Self::DEFAULT_MAX_ENTRIES,
        }
    }

    pub const fn per_second(burst: u32, per_second: u32) -> Self {
        Self::new(burst, per_second, Duration::from_secs(1))
    }

    pub const fn per_minute(burst: u32, per_minute: u32) -> Self {
        Self::new(burst, per_minute, Duration::from_secs(60))
    }

    pub const fn with_max_entries(mut self, max_entries: usize) -> Self {
        self.max_entries = max_entries;
        self
    }

    pub const fn burst(&self) -> u32 {
        self.burst
    }

    pub const fn refill_per_interval(&self) -> u32 {
        self.refill_per_interval
    }

    pub const fn interval(&self) -> Duration {
        self.interval
    }

    pub const fn max_entries(&self) -> usize {
        self.max_entries
    }

    fn fast_decision(&self, cost: u32) -> Option<RateLimitDecision> {
        if cost == 0 || self.max_entries == 0 {
            return Some(RateLimitDecision::allowed());
        }
        if cost > self.burst {
            return Some(RateLimitDecision::limited(Duration::MAX));
        }
        if self.interval.is_zero() && self.refill_per_interval > 0 {
            return Some(RateLimitDecision::allowed());
        }
        None
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RateLimitDecision {
    allowed: bool,
    retry_after: Duration,
}

impl RateLimitDecision {
    pub const fn allowed() -> Self {
        Self {
            allowed: true,
            retry_after: Duration::ZERO,
        }
    }

    pub const fn limited(retry_after: Duration) -> Self {
        Self {
            allowed: false,
            retry_after,
        }
    }

    pub const fn is_allowed(self) -> bool {
        self.allowed
    }

    pub const fn is_limited(self) -> bool {
        !self.allowed
    }

    pub const fn retry_after(self) -> Option<Duration> {
        if self.allowed {
            None
        } else {
            Some(self.retry_after)
        }
    }
}

#[derive(Component, Clone, Debug)]
pub struct RateLimiter<K: Eq + Hash + Send + Sync + 'static> {
    pub policy: RateLimitPolicy,
    buckets: HashMap<K, Bucket>,
}

impl<K: Eq + Hash + Send + Sync + 'static> RateLimiter<K> {
    pub fn new(policy: RateLimitPolicy) -> Self {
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
            limiter.buckets.retain(|_, b| !b.is_idle(now, policy));
        }
        Self
    }
}

impl<K: Eq + Hash + Send + Sync + 'static> From<(&RateLimiter<K>, Instant, &K, u32)>
    for RateLimitDecision
{
    fn from((limiter, now, key, cost): (&RateLimiter<K>, Instant, &K, u32)) -> Self {
        if let Some(decision) = limiter.policy.fast_decision(cost) {
            return decision;
        }
        let Some(bucket) = limiter.buckets.get(key) else {
            return Self::allowed();
        };
        let mut snapshot = *bucket;
        snapshot.refill(now, limiter.policy);
        if snapshot.tokens >= cost {
            Self::allowed()
        } else {
            Self::limited(snapshot.retry_after(cost, limiter.policy))
        }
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
        if let Some(decision) = policy.fast_decision(cost) {
            return decision;
        }
        if let Some(bucket) = limiter.buckets.get_mut(&key) {
            bucket.refill(now, policy);
            if bucket.tokens >= cost {
                bucket.tokens -= cost;
                return Self::allowed();
            }
            return Self::limited(bucket.retry_after(cost, policy));
        }
        if limiter.buckets.len() >= policy.max_entries {
            limiter.buckets.retain(|_, b| !b.is_idle(now, policy));
            if limiter.buckets.len() >= policy.max_entries {
                return Self::allowed();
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
        Self::allowed()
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

impl Bucket {
    fn refill(&mut self, now: Instant, policy: RateLimitPolicy) {
        if self.tokens >= policy.burst {
            self.tokens = policy.burst;
            self.remainder = 0;
            if now > self.last_refill {
                self.last_refill = now;
            }
            return;
        }
        if policy.refill_per_interval == 0 {
            if now > self.last_refill {
                self.last_refill = now;
            }
            return;
        }
        let interval_nanos = policy.interval.as_nanos();
        if interval_nanos == 0 {
            self.tokens = policy.burst;
            self.remainder = 0;
            if now > self.last_refill {
                self.last_refill = now;
            }
            return;
        }
        let elapsed_nanos = now.saturating_duration_since(self.last_refill).as_nanos();
        if elapsed_nanos == 0 {
            return;
        }
        let rate = u128::from(policy.refill_per_interval);
        let total = self
            .remainder
            .saturating_add(elapsed_nanos.saturating_mul(rate));
        let gained = total / interval_nanos;
        let missing = u128::from(policy.burst - self.tokens);
        if gained >= missing {
            self.tokens = policy.burst;
            self.remainder = 0;
        } else {
            self.tokens += gained as u32;
            self.remainder = total % interval_nanos;
        }
        self.last_refill = now;
    }

    fn retry_after(&self, cost: u32, policy: RateLimitPolicy) -> Duration {
        if self.tokens >= cost {
            return Duration::ZERO;
        }
        if cost > policy.burst || policy.refill_per_interval == 0 {
            return Duration::MAX;
        }
        let interval_nanos = policy.interval.as_nanos();
        if interval_nanos == 0 {
            return Duration::ZERO;
        }
        let deficit = u128::from(cost - self.tokens);
        let needed_units = deficit
            .saturating_mul(interval_nanos)
            .saturating_sub(self.remainder);
        let wait_nanos = needed_units.div_ceil(u128::from(policy.refill_per_interval));
        Self::duration_from_nanos_saturating(wait_nanos)
    }

    fn is_idle(&self, now: Instant, policy: RateLimitPolicy) -> bool {
        let mut current = *self;
        current.refill(now, policy);
        current.tokens >= policy.burst
    }

    fn duration_from_nanos_saturating(nanos: u128) -> Duration {
        let secs = nanos / 1_000_000_000;
        if secs > u128::from(u64::MAX) {
            return Duration::MAX;
        }
        let subsec_nanos = (nanos % 1_000_000_000) as u32;
        Duration::new(secs as u64, subsec_nanos)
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
        let current = *now.get_or_insert_with(|| clock.now());
        let policy = limiter.policy;
        if limiter
            .buckets
            .values()
            .any(|bucket| bucket.is_idle(current, policy))
        {
            limiter
                .buckets
                .retain(|_, bucket| !bucket.is_idle(current, policy));
        }
    }
}

#[cfg(test)]
mod tests {
    use bevy_ecs::system::RunSystemOnce;

    use super::*;

    fn setup<K: Eq + Hash + Send + Sync + 'static>(
        policy: RateLimitPolicy,
    ) -> (App, Clock, Entity) {
        let clock = Clock::fake(1_000);
        let mut app = App::new();
        app.insert_resource(clock.clone())
            .add_plugins((TimePlugin, RateLimitPlugin::<K>::default()));
        let entity = app.world_mut().spawn(RateLimiter::<K>::new(policy)).id();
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
                        return RateLimitDecision::allowed();
                    };
                    RateLimitDecision::from((&mut *limiter, clock.now(), key.take().unwrap()))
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
                        return RateLimitDecision::allowed();
                    };
                    RateLimitDecision::from((&mut *limiter, clock.now(), key.take().unwrap(), cost))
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
                    return RateLimitDecision::allowed();
                };
                RateLimitDecision::from((limiter, clock.now(), &key))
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
        let (mut app, clock, entity) = setup::<&'static str>(RateLimitPolicy::per_second(2, 3));

        assert_eq!(check(&mut app, entity, "a"), RateLimitDecision::allowed());
        assert_eq!(check(&mut app, entity, "a"), RateLimitDecision::allowed());
        let limited = check(&mut app, entity, "a");
        assert!(limited.is_limited());
        assert_eq!(
            limited.retry_after(),
            Some(Duration::from_nanos(333_333_334))
        );

        for _ in 0..3 {
            clock.advance(Duration::from_millis(100));
            assert!(peek(&mut app, entity, "a").is_limited());
        }
        clock.advance(Duration::from_nanos(33_333_333));
        let almost = check(&mut app, entity, "a");
        assert_eq!(almost.retry_after(), Some(Duration::from_nanos(1)));

        clock.advance(Duration::from_nanos(1));
        assert!(peek(&mut app, entity, "a").is_allowed());
        assert!(check(&mut app, entity, "a").is_allowed());
        assert!(check(&mut app, entity, "a").is_limited());

        clock.advance(Duration::from_nanos(333_333_333));
        assert!(check(&mut app, entity, "a").is_allowed());
        clock.advance(Duration::from_nanos(333_333_333));
        assert!(check(&mut app, entity, "a").is_allowed());
    }

    #[test]
    fn retry_after_reports_exact_remaining_wait_until_next_token() {
        let (mut app, clock, entity) = setup::<&'static str>(RateLimitPolicy::per_minute(1, 60));

        assert!(check(&mut app, entity, "client").is_allowed());
        assert_eq!(
            check(&mut app, entity, "client").retry_after(),
            Some(Duration::from_secs(1))
        );

        clock.advance(Duration::from_millis(250));
        assert_eq!(
            peek(&mut app, entity, "client").retry_after(),
            Some(Duration::from_millis(750))
        );
        clock.advance(Duration::from_millis(749));
        assert_eq!(
            check(&mut app, entity, "client").retry_after(),
            Some(Duration::from_millis(1))
        );
        clock.advance(Duration::from_millis(1));
        assert!(check(&mut app, entity, "client").is_allowed());
    }

    #[test]
    fn independent_keys_do_not_interfere() {
        let (mut app, clock, entity) = setup::<&'static str>(RateLimitPolicy::per_second(1, 1));

        assert!(check(&mut app, entity, "alpha").is_allowed());
        assert!(check(&mut app, entity, "alpha").is_limited());
        assert!(check(&mut app, entity, "beta").is_allowed());
        assert!(check(&mut app, entity, "beta").is_limited());
        assert_eq!(tracked::<&'static str>(&mut app, entity), 2);

        clock.advance(Duration::from_secs(1));
        assert!(check(&mut app, entity, "alpha").is_allowed());
        assert!(peek(&mut app, entity, "beta").is_allowed());
    }

    #[test]
    fn max_entries_evicts_idle_buckets_first_then_fails_open() {
        let (mut app, clock, entity) =
            setup::<&'static str>(RateLimitPolicy::per_second(2, 2).with_max_entries(2));

        assert!(check(&mut app, entity, "k1").is_allowed());
        assert!(check(&mut app, entity, "k2").is_allowed());
        assert_eq!(tracked::<&'static str>(&mut app, entity), 2);

        assert!(check(&mut app, entity, "k3").is_allowed());
        assert_eq!(tracked::<&'static str>(&mut app, entity), 2);
        assert!(check(&mut app, entity, "k3").is_allowed());
        assert!(check(&mut app, entity, "k3").is_allowed());
        assert_eq!(tracked::<&'static str>(&mut app, entity), 2);

        clock.advance(Duration::from_millis(500));
        assert!(check(&mut app, entity, "k3").is_allowed());
        assert_eq!(tracked::<&'static str>(&mut app, entity), 1);
        assert!(check(&mut app, entity, "k3").is_allowed());
        assert!(check(&mut app, entity, "k3").is_limited());

        app.world_mut()
            .run_system_once(move |mut limiters: Query<&mut RateLimiter<&'static str>>| {
                if let Ok(mut limiter) = limiters.get_mut(entity) {
                    let _ = RateLimitPolicyApplied::from((
                        &mut *limiter,
                        RateLimitPolicy::per_second(2, 2).with_max_entries(0),
                    ));
                }
            })
            .unwrap();
        assert_eq!(tracked::<&'static str>(&mut app, entity), 0);
        assert!(check(&mut app, entity, "k3").is_allowed());
        assert_eq!(tracked::<&'static str>(&mut app, entity), 0);
    }

    #[test]
    fn check_cost_handles_multi_token_requests_without_partial_consumption() {
        let (mut app, clock, entity) = setup::<&'static str>(RateLimitPolicy::per_second(5, 2));

        assert_eq!(
            check_cost(&mut app, entity, "job", 6),
            RateLimitDecision::limited(Duration::MAX)
        );
        assert_eq!(tracked::<&'static str>(&mut app, entity), 0);

        assert!(check_cost(&mut app, entity, "job", 3).is_allowed());
        let refused = check_cost(&mut app, entity, "job", 4);
        assert_eq!(refused, RateLimitDecision::limited(Duration::from_secs(1)));

        assert!(check_cost(&mut app, entity, "job", 2).is_allowed());
        assert!(check_cost(&mut app, entity, "job", 0).is_allowed());
        assert_eq!(
            check_cost(&mut app, entity, "job", 1),
            RateLimitDecision::limited(Duration::from_millis(500))
        );

        clock.advance(Duration::from_secs(1));
        assert!(check_cost(&mut app, entity, "job", 2).is_allowed());
    }

    #[test]
    fn zero_refill_enforces_fixed_burst_without_idle_eviction() {
        let (mut app, clock, entity) = setup::<&'static str>(RateLimitPolicy::per_second(2, 0));

        assert!(check(&mut app, entity, "key").is_allowed());
        assert!(check(&mut app, entity, "key").is_allowed());
        assert_eq!(
            check(&mut app, entity, "key"),
            RateLimitDecision::limited(Duration::MAX)
        );

        clock.advance(Duration::from_secs(3600));
        app.world_mut()
            .run_system_once(
                move |clock: Res<Clock>, mut limiters: Query<&mut RateLimiter<&'static str>>| {
                    if let Ok(mut limiter) = limiters.get_mut(entity) {
                        let _ = RateLimitIdleEvicted::from((&mut *limiter, clock.now()));
                    }
                },
            )
            .unwrap();
        assert_eq!(tracked::<&'static str>(&mut app, entity), 1);
        assert_eq!(
            check(&mut app, entity, "key"),
            RateLimitDecision::limited(Duration::MAX)
        );

        app.world_mut()
            .run_system_once(move |mut limiters: Query<&mut RateLimiter<&'static str>>| {
                if let Ok(mut limiter) = limiters.get_mut(entity) {
                    let _ = RateLimitCleared::from(&mut *limiter);
                }
            })
            .unwrap();
        assert_eq!(tracked::<&'static str>(&mut app, entity), 0);
        assert!(check(&mut app, entity, "key").is_allowed());
    }

    #[test]
    fn plugin_is_idempotent_and_prunes_idle_buckets_automatically() {
        let clock = Clock::fake(1_000);
        let mut app = App::new();
        app.insert_resource(clock.clone()).add_plugins((
            TimePlugin,
            RateLimitPlugin::<String>::default(),
            RateLimitPlugin::<String>::default(),
        ));

        let entity = app
            .world_mut()
            .spawn(RateLimiter::<String>::new(RateLimitPolicy::per_second(
                2, 1,
            )))
            .id();

        assert!(check(&mut app, entity, "first".to_string()).is_allowed());
        assert!(check(&mut app, entity, "second".to_string()).is_allowed());
        assert!(check(&mut app, entity, "second".to_string()).is_allowed());
        assert_eq!(tracked::<String>(&mut app, entity), 2);

        app.update();
        assert_eq!(tracked::<String>(&mut app, entity), 2);

        clock.advance(Duration::from_secs(1));
        app.update();
        assert_eq!(tracked::<String>(&mut app, entity), 1);

        clock.advance(Duration::from_secs(1));
        app.update();
        assert_eq!(tracked::<String>(&mut app, entity), 0);
    }
}
