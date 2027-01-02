use std::path::PathBuf;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_log::prelude::*;
use vmux_api::command_bar::CommandBarResultItem;
use vmux_contract::layout::stack::FocusedStack;
use vmux_contract::team::User;
use vmux_contract::terminal::{TerminalSpawnRequest, TerminalSpawnTarget};
use vmux_contract::{CommandBarContribution, CommandBarQueryChanged, ContributionActivated};
use vmux_ecs::{JsonArguments, PageMetadata};
use vmux_manifest::command::{CommandBarDismiss, CommandInvocation, ResolvedLocale};
use vmux_ui::i18n::{LocalizedText, translate};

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
    if request.start
        || !vmux_path::NavigationAnalysis::from(vmux_path::NavigationText(query)).looks_like_path
    {
        return;
    }
    let path = query.to_string();
    commands.spawn((
        Name::new("Terminal command-bar row"),
        CommandBarContribution {
            row: CommandBarResultItem {
                key: "terminal".to_string(),
                leading: ">_".to_string(),
                title: translate("command-open-terminal"),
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
    trigger: On<ContributionActivated>,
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
    locales: Query<&ResolvedLocale>,
    users: Query<Entity, With<User>>,
    mut spawn: MessageWriter<TerminalSpawnRequest>,
    mut invocations: MessageWriter<CommandInvocation>,
    mut commands: Commands,
) {
    let webview = trigger.event().target;
    let value = &trigger.event().value;
    let running = pid_indexes.iter().find_map(|index| {
        index.by_pid.iter().find_map(|(&pid, &entity)| {
            (String::from(pid::PidUrl(Pid(pid))) == *value).then_some(entity)
        })
    });
    if let Some(entity) = running {
        commands.trigger(vmux_ecs::ActivateRequest { entity });
        commands.trigger(CommandBarDismiss {
            webview,
            restore_keyboard: false,
        });
        return;
    }

    if value.starts_with(TerminalPlugin::url()) {
        warn!("no terminal pane for {}; spawning new", value);
    }
    let cwd = if value.is_empty() || value.contains("://") {
        None
    } else if let Some(rest) = value.strip_prefix("~/") {
        Some(
            vmux_path::UserHome::try_from(())
                .ok()
                .map(|home| home.as_path().join(rest))
                .unwrap_or_else(|| PathBuf::from(value)),
        )
    } else if value.starts_with('/') {
        Some(PathBuf::from(value))
    } else {
        Some(
            vmux_path::UserHome::try_from(())
                .ok()
                .map(|home| home.as_path().join(value))
                .unwrap_or_else(|| PathBuf::from(value)),
        )
    };
    let locale = locales
        .iter()
        .next()
        .map(|locale| locale.0.clone())
        .unwrap_or_default();
    if let Some(pane) = focus.pane {
        spawn.write(TerminalSpawnRequest {
            cwd,
            target: TerminalSpawnTarget::NewStackInPane(pane),
            metadata: Some(PageMetadata {
                url: TerminalPlugin::url().to_string(),
                title: String::from(LocalizedText(&locale, "command-terminal")),
                ..Default::default()
            }),
        });
    } else {
        let caller = users.single().unwrap_or(Entity::PLACEHOLDER);
        invocations.write(CommandInvocation {
            caller,
            id: "open_in_new_stack".to_string(),
            arguments: JsonArguments(serde_json::json!({ "url": TerminalPlugin::url() })),
        });
    }
    commands.trigger(CommandBarDismiss {
        webview,
        restore_keyboard: true,
    });
}
