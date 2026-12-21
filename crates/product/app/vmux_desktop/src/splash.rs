use std::time::Duration;

use bevy::prelude::*;
use vmux_ecs::time::{Clock, Deadline, DeadlinePlugin};
use vmux_window::macos_glass::{NativeSplashPanel, SplashPanelHandle};

use crate::boot_status::{
    Closed, Dismissal, PageCounts, PresentedAt, SplashRequestSet, SplashStatus,
};
use crate::platform::{DesktopPlatform, Host};

pub(crate) struct SplashPlugin;

struct SplashFade;

impl Plugin for SplashPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(DeadlinePlugin::<SplashFade>::default())
            .init_non_send::<SplashPanelHandle>()
            .add_systems(PostStartup, show)
            .add_systems(
                Last,
                (update_text, dismiss, drain)
                    .chain()
                    .after(SplashRequestSet),
            );
    }
}

fn show(
    mut state: NonSendMut<SplashPanelHandle>,
    boot: Single<(Entity, &SplashStatus, &PageCounts)>,
    clock: Res<Clock>,
    mut commands: Commands,
) {
    if state.panel.is_some() {
        return;
    }
    let (owner, boot, pages) = *boot;
    if Host::background_enabled() {
        commands.entity(owner).insert(Closed);
        return;
    }
    let Some(panel) = NativeSplashPanel::show(
        vmux_profile::Product::name(),
        &crate::boot_status::SplashStatusView(boot).display(pages),
    ) else {
        return;
    };
    state.panel = Some(panel);
    state.owner = Some(owner);
    commands
        .entity(owner)
        .insert(PresentedAt(vmux_ecs::time::ClockOps(&clock).now()));
}

fn dismiss(
    mut state: NonSendMut<SplashPanelHandle>,
    requests: Query<Entity, With<Dismissal>>,
    clock: Res<Clock>,
    mut commands: Commands,
) {
    for owner in &requests {
        if state.owner != Some(owner) || state.fade_started.is_some() {
            continue;
        }
        let Some(panel) = state.panel.as_ref() else {
            continue;
        };
        panel.begin_fade_out();
        state.fade_started = Some(vmux_ecs::time::ClockOps(&clock).now());
        commands.entity(owner).insert(Deadline::<SplashFade>::after(
            &clock,
            Duration::from_millis(280),
        ));
    }
}

fn drain(
    mut state: NonSendMut<SplashPanelHandle>,
    owners: Query<(), With<SplashStatus>>,
    clock: Res<Clock>,
    mut commands: Commands,
) {
    let Some(owner) = state.owner else {
        return;
    };
    let current = owners.contains(owner);
    let cancelled = !current;
    if !cancelled
        && state.fade_started.is_none_or(|started| {
            vmux_ecs::time::ClockOps(&clock).elapsed_since(started) < Duration::from_millis(280)
        })
    {
        return;
    }
    drop(state.panel.take());
    state.fade_started = None;
    let owner = state.owner.take();
    if let Some(owner) = owner
        && current
    {
        commands
            .entity(owner)
            .try_insert(Closed)
            .try_remove::<Deadline<SplashFade>>();
    }
}

fn update_text(state: NonSend<SplashPanelHandle>, owners: Query<(&SplashStatus, &PageCounts)>) {
    let Some(owner) = state.owner else {
        return;
    };
    if let (Some(panel), Ok((status, pages))) = (&state.panel, owners.get(owner)) {
        panel.update_status(&crate::boot_status::SplashStatusView(status).display(pages));
    }
}
