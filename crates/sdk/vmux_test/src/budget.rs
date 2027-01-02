use std::time::Instant;

use bevy_app::{App, Plugin, PostUpdate, PreUpdate};
use bevy_ecs::archetype::Archetypes;
use bevy_ecs::message::{Message, MessageWriter};
use bevy_ecs::prelude::{Component, Entity, Query, Res, Resource};
use vmux_time::Clock;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PerfBudgetPlugin;

#[derive(Resource)]
struct PerfBudgetRegistered;

impl Plugin for PerfBudgetPlugin {
    fn build(&self, app: &mut App) {
        if app.world().contains_resource::<PerfBudgetRegistered>() {
            return;
        }
        app.insert_resource(PerfBudgetRegistered)
            .add_message::<PerfViolation>()
            .add_systems(PreUpdate, mark_tick_start)
            .add_systems(PostUpdate, sample_perf_budgets);
    }

    fn is_unique(&self) -> bool {
        false
    }
}

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[require(PerfSample, PerfSampleHistory)]
pub struct PerfBudget {
    pub max_entities: Option<usize>,
    pub max_archetypes: Option<usize>,
    pub max_tick_us: Option<u64>,
}

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PerfSample {
    pub tick: u64,
    pub entities: usize,
    pub archetypes: usize,
    pub tick_us: u64,
}

#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub struct PerfSampleHistory {
    pub samples: Vec<PerfSample>,
    pub last_tick_instant: Option<Instant>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PerfBudgetKind {
    Entities,
    Archetypes,
    TickDurationUs,
}

#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct PerfViolation {
    pub monitor: Entity,
    pub tick: u64,
    pub kind: PerfBudgetKind,
    pub actual: u64,
    pub limit: u64,
}

fn mark_tick_start(clock: Option<Res<Clock>>, mut histories: Query<&mut PerfSampleHistory>) {
    let now = match clock {
        Some(ref clock) => Instant::from(&**clock),
        None => Instant::from(&Clock::default()),
    };
    for mut history in &mut histories {
        history.last_tick_instant = Some(now);
    }
}

fn sample_perf_budgets(
    clock: Option<Res<Clock>>,
    archetypes: &Archetypes,
    mut monitors: Query<(Entity, &PerfBudget, &mut PerfSample, &mut PerfSampleHistory)>,
    mut violations: MessageWriter<PerfViolation>,
) {
    let now = match clock {
        Some(ref clock) => Instant::from(&**clock),
        None => Instant::from(&Clock::default()),
    };
    let mut entity_count = 0usize;
    for archetype in archetypes.iter() {
        entity_count += archetype.len() as usize;
    }
    let archetype_count = archetypes.len();
    for (monitor, budget, mut latest, mut history) in &mut monitors {
        let tick = history.samples.len() as u64;
        let elapsed_us = history.last_tick_instant.map_or(0, |started| {
            u64::try_from(now.saturating_duration_since(started).as_micros()).unwrap_or(u64::MAX)
        });
        let sample = PerfSample {
            tick,
            entities: entity_count,
            archetypes: archetype_count,
            tick_us: elapsed_us,
        };
        *latest = sample;
        history.samples.push(sample);
        if let Some(limit) = budget.max_entities
            && entity_count > limit
        {
            violations.write(PerfViolation {
                monitor,
                tick,
                kind: PerfBudgetKind::Entities,
                actual: entity_count as u64,
                limit: limit as u64,
            });
        }
        if let Some(limit) = budget.max_archetypes
            && archetype_count > limit
        {
            violations.write(PerfViolation {
                monitor,
                tick,
                kind: PerfBudgetKind::Archetypes,
                actual: archetype_count as u64,
                limit: limit as u64,
            });
        }
        if let Some(limit) = budget.max_tick_us
            && elapsed_us > limit
        {
            violations.write(PerfViolation {
                monitor,
                tick,
                kind: PerfBudgetKind::TickDurationUs,
                actual: elapsed_us,
                limit,
            });
        }
    }
}
