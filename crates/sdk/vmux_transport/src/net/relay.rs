use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::{
    Commands, Entity, IntoScheduleConfigs, MessageReader, MessageWriter, Query, With,
};

use super::NetSet;
use super::model::{
    LocalNode, NearestRelay, NearestRelaySelected, NetClockMs, RegionRtt, RelayProbeRecorded,
    RelayRegion, SwitchCooldown,
};

pub(super) struct RelayPlugin;

impl Plugin for RelayPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, record_region_probes.in_set(NetSet::Reconcile))
            .add_systems(Update, select_nearest.in_set(NetSet::Route));
    }
}

fn record_region_probes(
    mut reader: MessageReader<RelayProbeRecorded>,
    mut nodes: Query<&mut NetClockMs, With<LocalNode>>,
    regions: Query<(Entity, &RelayRegion)>,
    mut commands: Commands,
) {
    let events: Vec<RelayProbeRecorded> = reader.read().cloned().collect();
    if events.is_empty() {
        return;
    }
    let max_now = events.iter().map(|event| event.now_ms).max().unwrap_or(0);
    for mut clock in &mut nodes {
        clock.0 = clock.0.max(max_now);
    }
    for event in events {
        for (entity, region) in &regions {
            if region.id == event.region_id {
                commands.entity(entity).insert(RegionRtt {
                    rtt_ms: event.rtt_ms,
                    sampled_at_ms: event.now_ms,
                });
            }
        }
    }
}

fn select_nearest(
    mut nodes: Query<(&mut NearestRelay, &mut SwitchCooldown, &NetClockMs), With<LocalNode>>,
    regions: Query<(&RelayRegion, &RegionRtt)>,
    mut selected: MessageWriter<NearestRelaySelected>,
) {
    let mut best: Option<(&RelayRegion, u32)> = None;
    for (region, sample) in &regions {
        let better = best.is_none_or(|(current, rtt)| {
            sample.rtt_ms < rtt || (sample.rtt_ms == rtt && region.id < current.id)
        });
        if better {
            best = Some((region, sample.rtt_ms));
        }
    }
    let Some((best_region, best_rtt)) = best else {
        return;
    };
    for (mut nearest, mut cooldown, clock) in &mut nodes {
        if nearest.0.as_ref() == Some(&best_region.id) {
            continue;
        }
        if let Some(current_id) = nearest.0.as_ref() {
            let current_rtt = regions
                .iter()
                .find(|(region, _)| region.id == *current_id)
                .map(|(_, sample)| sample.rtt_ms);
            if current_rtt.is_some_and(|rtt| best_rtt >= rtt) {
                continue;
            }
            let cooled_down = cooldown
                .last_switch_ms
                .is_none_or(|last| clock.0.saturating_sub(last) >= cooldown.window_ms);
            if !cooled_down {
                continue;
            }
        }
        nearest.0 = Some(best_region.id.clone());
        cooldown.last_switch_ms = Some(clock.0);
        selected.write(NearestRelaySelected {
            region_id: best_region.id.clone(),
            rtt_ms: best_rtt,
        });
    }
}
