use std::path::PathBuf;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_command::{CommandBarDismiss, CommandInvocation, ResolvedLocale};
use vmux_ecs::terminal::{TerminalSpawnRequest, TerminalSpawnTarget};
use vmux_ecs::{
    CommandBarContribution, CommandBarContributionActivated, CommandBarQueryChanged, PageMetadata,
};
use vmux_layout::stack::FocusedStack;
use vmux_ui::i18n::Locale;

use super::TerminalPlugin;
use crate::pid::{self, Pid};

pub(super) struct TerminalCommandBarPlugin;

impl Plugin for TerminalCommandBarPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(open)
            .add_observer(contribute)
            .add_observer(activate);
    }
}

#[derive(Component)]
struct TerminalContribution(String);

#[derive(EntityEvent)]
struct OpenFromCommandBar {
    #[event_target]
    target: Entity,
    value: String,
}

fn contribute(
    trigger: On<CommandBarQueryChanged>,
    existing: Query<(Entity, &ChildOf), With<TerminalContribution>>,
    mut commands: Commands,
) {
    let request = trigger.event();
    for (entity, parent) in &existing {
        if parent.parent() == request.target {
            commands.entity(entity).despawn();
        }
    }
    let query = request.query.trim();
    if request.start || !vmux_path::NavigationText::new(query).looks_like_path() {
        return;
    }
    let path = query.to_string();
    commands.spawn((
        Name::new("Terminal command-bar row"),
        CommandBarContribution {
            row: vmux_api::command_bar::CommandBarResultItem {
                key: "terminal".to_string(),
                leading: ">_".to_string(),
                title: vmux_ui::i18n::translate("command-open-terminal"),
                subtitle: path.clone(),
                file_path: path.clone(),
                ..Default::default()
            },
            rank: if query.ends_with('/') { -200 } else { -100 },
            close: false,
            ..Default::default()
        },
        TerminalContribution(path),
        ChildOf(request.target),
    ));
}

fn activate(
    trigger: On<CommandBarContributionActivated>,
    contributions: Query<&TerminalContribution>,
    mut commands: Commands,
) {
    let Ok(contribution) = contributions.get(trigger.event().target) else {
        return;
    };
    commands.trigger(OpenFromCommandBar {
        target: trigger.event().webview,
        value: contribution.0.clone(),
    });
}

fn open(
    trigger: On<OpenFromCommandBar>,
    focus: FocusedStack,
    pid_indexes: Query<&pid::PidToEntity>,
    locale: Option<Res<ResolvedLocale>>,
    users: Query<Entity, With<vmux_ecs::team::User>>,
    mut spawn: MessageWriter<TerminalSpawnRequest>,
    mut invocations: MessageWriter<CommandInvocation>,
    mut commands: Commands,
) {
    let webview = trigger.event().target;
    let value = &trigger.event().value;
    let running = pid_indexes.iter().find_map(|index| {
        pid::PidLookup(index).iter().find_map(|(pid, entity)| {
            (pid::PidUrl(Pid(pid)).page_url() == *value).then_some(entity)
        })
    });
    if let Some(entity) = running {
        commands.trigger(vmux_ecs::ActivateRequest { entity });
        commands.trigger(CommandBarDismiss::new(webview, false));
        return;
    }

    if value.starts_with(TerminalPlugin::url()) {
        tracing::warn!("no terminal pane for {}; spawning new", value);
    }
    let cwd = if value.is_empty() || value.contains("://") {
        None
    } else if let Some(rest) = value.strip_prefix("~/") {
        std::env::var("HOME")
            .map(|home| PathBuf::from(home).join(rest))
            .or_else(|_| Ok::<_, std::convert::Infallible>(PathBuf::from(value)))
            .ok()
    } else if value.starts_with('/') {
        Some(PathBuf::from(value))
    } else {
        std::env::var("HOME")
            .map(|home| PathBuf::from(home).join(value))
            .or_else(|_| Ok::<_, std::convert::Infallible>(PathBuf::from(value)))
            .ok()
    };
    let locale = locale
        .as_deref()
        .map(|locale| locale.0.clone())
        .unwrap_or_else(Locale::preferred);
    if let Some(pane) = focus.pane {
        spawn.write(TerminalSpawnRequest {
            cwd,
            target: TerminalSpawnTarget::NewStackInPane(pane),
            metadata: Some(PageMetadata {
                url: TerminalPlugin::url().to_string(),
                title: locale.translate("command-terminal"),
                ..Default::default()
            }),
        });
    } else {
        let caller = users.single().unwrap_or(Entity::PLACEHOLDER);
        invocations.write(
            CommandInvocation::new(caller, "open_in_new_stack")
                .with_arguments(serde_json::json!({ "url": TerminalPlugin::url() })),
        );
    }
    commands.trigger(CommandBarDismiss::new(webview, true));
}
