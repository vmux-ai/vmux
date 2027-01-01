use std::time::{Duration, Instant};

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_state::prelude::*;
use vmux_ecs::time::{Clock, Deadline, DeadlinePlugin};
use vmux_window::macos_glass::{self, MacosSplashSet, SplashPanel, SplashPanelActive};

use crate::boot_status::{
    BootPhase, BootStatusText, Closed, Dismissal, PageCounts, PresentedAt, SplashRequestSet,
    SplashStatus,
};
use crate::platform::DesktopEnvConfig;

pub(crate) struct SplashPlugin;

struct SplashFade;

#[derive(Component)]
struct FadeStarted(Instant);

impl Plugin for SplashPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            DeadlinePlugin::<SplashFade>::default(),
            macos_glass::SplashPlugin,
        ))
        .add_observer(record_presented)
        .add_systems(PostStartup, show.before(MacosSplashSet::Sync))
        .add_systems(
            Last,
            (update_text, dismiss, drain)
                .chain()
                .after(SplashRequestSet)
                .before(MacosSplashSet::Sync),
        );
    }
}

fn show(
    boot: Single<(Entity, &PageCounts), (With<SplashStatus>, Without<SplashPanel>)>,
    phase: Res<State<BootPhase>>,
    mut commands: Commands,
) {
    let (owner, pages) = *boot;
    if DesktopEnvConfig::from(()).background {
        commands.entity(owner).insert(Closed);
        return;
    }
    commands.entity(owner).insert(SplashPanel {
        title: vmux_profile::Product::NAME.to_string(),
        status: String::from(BootStatusText {
            phase: *phase.get(),
            ready: pages.ready,
            total: pages.total,
        }),
        dismissing: false,
    });
}

fn record_presented(
    added: On<Add<SplashPanelActive>>,
    presented: Query<(), With<PresentedAt>>,
    clock: Res<Clock>,
    mut commands: Commands,
) {
    let owner = added.event_target();
    if !presented.contains(owner) {
        commands
            .entity(owner)
            .try_insert(PresentedAt(Instant::from(&*clock)));
    }
}

fn dismiss(
    mut requests: Query<(Entity, &mut SplashPanel), (With<Dismissal>, Without<FadeStarted>)>,
    clock: Res<Clock>,
    mut commands: Commands,
) {
    for (owner, mut panel) in &mut requests {
        panel.dismissing = true;
        commands.entity(owner).insert((
            FadeStarted(Instant::from(&*clock)),
            Deadline::<SplashFade>::from((&*clock, Duration::from_millis(280))),
        ));
    }
}

fn drain(
    panels: Query<(Entity, Option<&SplashStatus>, Option<&FadeStarted>), With<SplashPanel>>,
    clock: Res<Clock>,
    mut commands: Commands,
) {
    for (owner, status, fade_started) in &panels {
        let current = status.is_some();
        let ready_to_close = !current
            || fade_started
                .is_some_and(|started| &*clock - started.0 >= Duration::from_millis(280));
        if !ready_to_close {
            continue;
        }
        commands
            .entity(owner)
            .try_remove::<(SplashPanel, FadeStarted, Deadline<SplashFade>)>();
        if current {
            commands.entity(owner).try_insert(Closed);
        }
    }
}

fn update_text(
    phase: Res<State<BootPhase>>,
    mut owners: Query<(&PageCounts, &mut SplashPanel), With<SplashStatus>>,
    changed_pages: Query<(), (With<SplashStatus>, Changed<PageCounts>)>,
) {
    if !phase.is_changed() && changed_pages.is_empty() {
        return;
    }
    for (pages, mut panel) in &mut owners {
        let next = String::from(BootStatusText {
            phase: *phase.get(),
            ready: pages.ready,
            total: pages.total,
        });
        if panel.status != next {
            panel.status = next;
        }
    }
}
