use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_api::command_bar::{CommandBarResultItem, OpenRequest};
use vmux_contract::layout::stack::FocusedStack;
use vmux_contract::{CommandBarContribution, CommandBarQueryChanged, ContributionActivated};

use super::editing::ExLineSubmitted;

#[derive(Component)]
struct EditorContribution(String);

pub(super) struct CommandBarPlugin;

impl bevy_app::Plugin for CommandBarPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(contribute)
            .add_observer(open_path)
            .add_observer(run_ex);
    }
}

fn contribute(
    trigger: On<CommandBarQueryChanged>,
    existing: Query<(Entity, &ChildOf), With<EditorContribution>>,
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
        Name::new("Editor command-bar row"),
        CommandBarContribution {
            row: CommandBarResultItem {
                key: "editor".to_string(),
                leading: "\u{2261}".to_string(),
                title: vmux_i18n::translate("command-open-editor"),
                subtitle: path.clone(),
                file_path: path.clone(),
                ..Default::default()
            },
            rank: if query.ends_with('/') { -100 } else { -200 },
            close: true,
            ..Default::default()
        },
        EditorContribution(path),
        ChildOf(request.target),
    ));
}

fn open_path(
    trigger: On<ContributionActivated>,
    contributions: Query<&EditorContribution>,
    mut commands: Commands,
) {
    let Ok(contribution) = contributions.get(trigger.event().target) else {
        return;
    };
    commands.trigger(vmux_ecs::UiEvent {
        page: trigger.event().webview,
        payload: OpenRequest {
            value: format!("file://{}", contribution.0),
            open: trigger.event().open,
        },
    });
}

fn run_ex(
    trigger: On<ContributionActivated>,
    contributions: Query<&CommandBarContribution>,
    focus: FocusedStack,
    mut submitted: MessageWriter<ExLineSubmitted>,
) {
    let Ok(contribution) = contributions.get(trigger.event().target) else {
        return;
    };
    if !contribution.row.key.starts_with("editor_ex_") || contribution.value.is_empty() {
        return;
    }
    submitted.write(ExLineSubmitted {
        stack: focus.stack,
        line: contribution.value.clone(),
    });
}
