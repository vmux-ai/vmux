use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_api::command_bar::{
    CommandBarPicker, CommandBarResultItem, OpenRequest as CommandBarOpenUrlRequest,
};
use vmux_contract::layout::space::Space;
use vmux_contract::layout::tab::Tab;
use vmux_contract::layout::window::{FocusedWindow, Main, WindowHierarchy, WindowHost};
use vmux_contract::{CommandBarContribution, CommandBarQueryChanged, ContributionActivated};
use vmux_ecs::{DomainSet, PipelinePlugin, UiEvent};
use vmux_manifest::command::{CommandBarDismiss, CommandBarOpenRequest, ResolvedLocale};
use vmux_path::{NavigationAnalysis, NavigationText};
use vmux_profile::ActiveProfileQuery;
use vmux_ui::i18n::{LocalizedText, TranslationValue, translate, translate_with};

use super::{CommandBarSpaceOpenRequest, SpaceListRow, SpacePlugin};
use crate::event::{SpaceAttachRequest, SpaceRow};

pub(super) struct SpacePalettePlugin;

impl Plugin for SpacePalettePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(PipelinePlugin)
            .add_message::<CommandBarOpenRequest>()
            .add_systems(Update, open_command_bar.in_set(DomainSet::Domain))
            .add_observer(contribute)
            .add_observer(emit_contributions)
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
    mut requests: PopulatedMessageReader<CommandBarSpaceOpenRequest>,
    locales: Query<&ResolvedLocale>,
    mut open: MessageWriter<CommandBarOpenRequest>,
) {
    requests.clear();
    let locale = locales
        .iter()
        .next()
        .map(|locale| locale.0.clone())
        .unwrap_or_default();
    open.write(CommandBarOpenRequest {
        picker: Some(CommandBarPicker::new(SpaceContribution::PICKER_ID)),
        picker_placeholder: String::from(LocalizedText(&locale, "command-switch-space")),
        picker_numbered: true,
        keep_open: true,
        ..Default::default()
    });
}

#[derive(Event)]
struct SpaceContributionsReady {
    target: Entity,
    picker: Option<CommandBarPicker>,
    numbered: bool,
    show_manage: bool,
    rows: Vec<SpaceRow>,
}

fn contribute(
    trigger: On<CommandBarQueryChanged>,
    existing: Query<
        (Entity, &ChildOf),
        Or<(With<SpaceContribution>, With<ManageSpacesContribution>)>,
    >,
    spaces: Query<SpaceListRow, With<Space>>,
    nodes: Query<(Entity, Has<Tab>, Has<Main>, Option<&WindowHost>)>,
    profiles: Query<ActiveProfileQuery>,
    focused: FocusedWindow,
    hierarchy: WindowHierarchy,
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
        .is_some_and(|p| p.as_str() == SpaceContribution::PICKER_ID);
    if request.picker.is_some() && !picker {
        return;
    }
    let query = request.query.trim();
    let url = SpacePlugin::url();
    let page = query == url || query == url.trim_end_matches('/') || query.starts_with(url);
    if !picker
        && !page
        && (query.is_empty()
            || query.starts_with('>')
            || NavigationAnalysis::from(NavigationText(query)).looks_like_path)
    {
        return;
    }
    let main = nodes
        .get(request.target)
        .ok()
        .and_then(|(_, _, _, host)| host.map(|h| h.0))
        .or_else(|| focused.entity())
        .and_then(|window| {
            nodes
                .iter()
                .find(|(e, _, is_main, _)| *is_main && hierarchy.get(*e) == Some(window))
                .map(|(e, ..)| e)
        });
    let profile = profiles
        .single()
        .ok()
        .map_or("Personal", |p| p.name.as_str());
    let mut rows: Vec<(u32, SpaceRow)> = Vec::new();
    for row in &spaces {
        let local = main.is_none_or(|m| row.parent.parent() == m);
        let tabs = row.children.map_or(0, |children| {
            children
                .iter()
                .filter(|e| nodes.get(*e).is_ok_and(|(_, is_tab, _, _)| is_tab))
                .count() as u32
        });
        let order = row.order.map_or(u32::MAX, |o| o.0);
        if let Some((existing_order, existing_row)) =
            rows.iter_mut().find(|(_, r)| r.id == row.id.0)
        {
            *existing_order = (*existing_order).min(order);
            if local {
                existing_row.is_active = row.active;
                existing_row.tab_count = tabs;
            }
            continue;
        }
        rows.push((
            order,
            SpaceRow {
                id: row.id.0.clone(),
                name: row.name.to_string(),
                profile: profile.to_string(),
                is_active: local && row.active,
                tab_count: if local { tabs } else { 0 },
                startup_dir: String::new(),
                offline_only: false,
            },
        ));
    }
    rows.sort_by_key(|(order, _)| *order);
    let needle = query.to_ascii_lowercase();
    let matched: Vec<SpaceRow> = rows
        .into_iter()
        .map(|(_, row)| row)
        .filter(|row| {
            picker
                || page
                || row.name.to_ascii_lowercase().contains(&needle)
                || row.id.to_ascii_lowercase().contains(&needle)
                || row.profile.to_ascii_lowercase().contains(&needle)
        })
        .collect();
    commands.trigger(SpaceContributionsReady {
        target: request.target,
        picker: request.picker.clone(),
        numbered: picker && request.numbered,
        show_manage: picker,
        rows: matched,
    });
}

fn emit_contributions(trigger: On<SpaceContributionsReady>, mut commands: Commands) {
    let event = trigger.event();
    for (index, row) in event.rows.iter().enumerate() {
        let rank = index as i32;
        commands.spawn((
            Name::new(format!("Space command-bar row: {}", row.id)),
            CommandBarContribution {
                row: CommandBarResultItem {
                    key: format!("space:{}", row.id),
                    leading: if event.numbered {
                        rank.to_string()
                    } else {
                        String::new()
                    },
                    title: row.name.clone(),
                    subtitle: row.profile.clone(),
                    trailing: translate_with(
                        "command-tabs",
                        &[("count", TranslationValue::Number(i64::from(row.tab_count)))],
                    ),
                    active: row.is_active,
                    ..Default::default()
                },
                rank,
                close: false,
                picker: event.picker.clone(),
                numbered: event.numbered,
                preferred: row.is_active,
                pre_filtered: true,
                ..Default::default()
            },
            SpaceContribution(row.id.clone()),
            ChildOf(event.target),
        ));
    }
    if event.show_manage {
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
                picker: event.picker.clone(),
                pre_filtered: true,
                ..Default::default()
            },
            ManageSpacesContribution,
            ChildOf(event.target),
        ));
    }
}

fn activate_contribution(
    trigger: On<ContributionActivated>,
    spaces: Query<&SpaceContribution>,
    manage: Query<(), With<ManageSpacesContribution>>,
    mut commands: Commands,
) {
    let event = trigger.event();
    if let Ok(space) = spaces.get(event.target) {
        commands.trigger(UiEvent {
            page: event.webview,
            payload: SpaceAttachRequest {
                space_id: space.0.clone(),
            },
        });
        commands.trigger(CommandBarDismiss {
            webview: event.webview,
            restore_keyboard: false,
        });
        return;
    }
    if manage.contains(event.target) {
        commands.trigger(UiEvent {
            page: event.webview,
            payload: CommandBarOpenUrlRequest {
                value: SpacePlugin::url().to_string(),
                open: event.open,
            },
        });
    }
}
