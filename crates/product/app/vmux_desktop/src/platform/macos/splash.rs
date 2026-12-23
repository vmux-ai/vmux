use std::time::{Duration, Instant};

use bevy::prelude::*;
use vmux_ecs::time::{Clock, Deadline, DeadlinePlugin};
use vmux_window::macos_glass::{MacosSplashPlugin, MacosSplashSet, SplashPanel, SplashPanelActive};

use crate::boot_status::{
    Closed, Dismissal, PageCounts, PresentedAt, SplashRequestSet, SplashStatus,
};
use crate::platform::{DesktopPlatform, Host};

pub(crate) struct SplashPlugin;

struct SplashFade;

#[derive(Component)]
struct FadeStarted(Instant);

impl Plugin for SplashPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((DeadlinePlugin::<SplashFade>::default(), MacosSplashPlugin))
            .add_systems(PostStartup, show.before(MacosSplashSet::Sync))
            .add_systems(PostStartup, record_presented.after(MacosSplashSet::Sync))
            .add_systems(
                Last,
                (update_text, dismiss, drain)
                    .chain()
                    .after(SplashRequestSet)
                    .before(MacosSplashSet::Sync),
            )
            .add_systems(Last, record_presented.after(MacosSplashSet::Sync));
    }
}

fn show(
    boot: Single<(Entity, &SplashStatus, &PageCounts), Without<SplashPanel>>,
    mut commands: Commands,
) {
    let (owner, boot, pages) = *boot;
    if Host::background_enabled() {
        commands.entity(owner).insert(Closed);
        return;
    }
    commands.entity(owner).insert(SplashPanel {
        title: vmux_profile::Product::name().to_string(),
        status: boot.phase.display(pages.ready, pages.total),
        dismissing: false,
    });
}

fn record_presented(
    presented: Query<Entity, (Added<SplashPanelActive>, Without<PresentedAt>)>,
    clock: Res<Clock>,
    mut commands: Commands,
) {
    for owner in &presented {
        commands.entity(owner).insert(PresentedAt(clock.now()));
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
            FadeStarted(clock.now()),
            Deadline::<SplashFade>::after(&clock, Duration::from_millis(280)),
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
            || fade_started.is_some_and(|started| {
                clock.elapsed_since(started.0) >= Duration::from_millis(280)
            });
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
    mut owners: Query<
        (&SplashStatus, &PageCounts, &mut SplashPanel),
        Or<(Changed<SplashStatus>, Changed<PageCounts>)>,
    >,
) {
    for (status, pages, mut panel) in &mut owners {
        let next = status.phase.display(pages.ready, pages.total);
        if panel.status != next {
            panel.status = next;
        }
    }
}
