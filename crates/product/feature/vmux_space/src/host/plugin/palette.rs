use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_api::command_bar::{
    CommandBarPicker, CommandBarResultItem, OpenRequest as CommandBarOpenUrlRequest,
};
use vmux_ecs::{
    CommandBarContribution, CommandBarContributionActivated, CommandBarQueryChanged, DomainSet,
    PipelinePlugin,
};
use vmux_feature::command::{CommandBarDismiss, CommandBarOpenRequest, ResolvedLocale};
use vmux_path::NavigationText;
use vmux_ui::i18n::{Locale, TranslationValue, translate, translate_with};

use super::surface::SpaceRows;
use super::{CommandBarSpaceOpenRequest, SpacePlugin, SpaceWindow};
use crate::event::SpaceAttachRequest;

pub(super) struct SpacePalettePlugin;

impl Plugin for SpacePalettePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(PipelinePlugin)
            .add_message::<CommandBarOpenRequest>()
            .add_systems(Update, open_command_bar.in_set(DomainSet::Domain))
            .add_observer(contribute)
            .add_observer(activate_contribution);
    }
}

#[derive(Component)]
struct SpaceContribution(String);

impl SpaceContribution {
    const PICKER_ID: &'static str = "space";
}

#[derive(Component)]
struct ManageSpacesContribution;

fn open_command_bar(
    mut requests: MessageReader<CommandBarSpaceOpenRequest>,
    locale: Option<Res<ResolvedLocale>>,
    mut open: MessageWriter<CommandBarOpenRequest>,
) {
    if requests.read().count() > 0 {
        let locale = locale
            .as_deref()
            .map(|locale| locale.0.clone())
            .unwrap_or_else(Locale::preferred);
        open.write(CommandBarOpenRequest::picker_with(
            CommandBarPicker::new(SpaceContribution::PICKER_ID),
            Vec::new(),
            String::new(),
            locale.translate("command-switch-space"),
            false,
            true,
        ));
    }
}

fn contribute(
    trigger: On<CommandBarQueryChanged>,
    existing: Query<
        (Entity, &ChildOf),
        Or<(With<SpaceContribution>, With<ManageSpacesContribution>)>,
    >,
    rows: SpaceRows,
    space_window: SpaceWindow,
    mut commands: Commands,
) {
    let request = trigger.event();
    for (entity, parent) in &existing {
        if parent.parent() == request.target {
            commands.entity(entity).despawn();
        }
    }

    let picker = request
        .picker
        .as_ref()
        .is_some_and(|picker| picker.is(SpaceContribution::PICKER_ID));
    if request.picker.is_some() && !picker {
        return;
    }
    let query = request.query.trim();
    let page = query == SpacePlugin::url()
        || query == SpacePlugin::url().trim_end_matches('/')
        || query.starts_with(SpacePlugin::url());
    if !picker
        && !page
        && (query.is_empty()
            || query.starts_with('>')
            || NavigationText::new(query).looks_like_path())
    {
        return;
    }

    let main = space_window
        .for_webview(request.target)
        .map(|(_, main)| main);
    let rows = rows.list(main);
    let needle = query.to_ascii_lowercase();
    let numbered = picker && request.numbered;
    let mut rank = 0;
    for row in rows {
        if !picker
            && !page
            && !row.name.to_ascii_lowercase().contains(&needle)
            && !row.id.to_ascii_lowercase().contains(&needle)
            && !row.profile.to_ascii_lowercase().contains(&needle)
        {
            continue;
        }
        commands.spawn((
            Name::new(format!("Space command-bar row: {}", row.id)),
            CommandBarContribution {
                row: CommandBarResultItem {
                    key: format!("space:{}", row.id),
                    leading: if numbered {
                        rank.to_string()
                    } else {
                        String::new()
                    },
                    title: row.name,
                    subtitle: row.profile,
                    trailing: translate_with(
                        "command-tabs",
                        &[("count", TranslationValue::Number(i64::from(row.tab_count)))],
                    ),
                    active: row.is_active,
                    ..Default::default()
                },
                rank,
                close: false,
                picker: request.picker.clone(),
                numbered,
                preferred: row.is_active,
                pre_filtered: true,
                ..Default::default()
            },
            SpaceContribution(row.id),
            ChildOf(request.target),
        ));
        rank += 1;
    }

    if picker {
        commands.spawn((
            Name::new("Manage spaces command-bar row"),
            CommandBarContribution {
                row: CommandBarResultItem {
                    key: "space:manage".to_string(),
                    title: translate("command-manage-spaces"),
                    url: SpacePlugin::url().to_string(),
                    ..Default::default()
                },
                rank: i32::MAX,
                close: true,
                picker: request.picker.clone(),
                pre_filtered: true,
                ..Default::default()
            },
            ManageSpacesContribution,
            ChildOf(request.target),
        ));
    }
}

fn activate_contribution(
    trigger: On<CommandBarContributionActivated>,
    spaces: Query<&SpaceContribution>,
    manage: Query<(), With<ManageSpacesContribution>>,
    mut commands: Commands,
) {
    let event = trigger.event();
    if let Ok(space) = spaces.get(event.target) {
        commands.trigger(vmux_ecs::UiEvent {
            page: event.webview,
            payload: SpaceAttachRequest {
                space_id: space.0.clone(),
            },
        });
        commands.trigger(CommandBarDismiss::new(event.webview, false));
        return;
    }
    if manage.contains(event.target) {
        commands.trigger(vmux_ecs::UiEvent {
            page: event.webview,
            payload: CommandBarOpenUrlRequest {
                value: SpacePlugin::url().to_string(),
                open: event.open,
            },
        });
    }
}
