use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_i18n::Locale;

use super::{
    CommandContext, MenuCommandSelected, MenuContribution, MenuResolveInput, MenuTarget,
    ResolvedMenu, ResolvedMenuItemKind,
};
use crate::command::definition::{CommandDefinition, CommandInvocation};
use crate::command::locale::ResolvedLocale;
use crate::command::runtime::{WriteCommandBarSnapshots, WriteCommandRequests};
use crate::command::shortcut::Keymap;

pub struct CommandMenuPlugin;

impl Plugin for CommandMenuPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<MenuCommandSelected>()
            .add_systems(
                Update,
                dispatch_selection
                    .in_set(WriteCommandRequests)
                    .run_if(on_message::<MenuCommandSelected>),
            )
            .add_systems(
                Update,
                sync_resolved
                    .in_set(WriteCommandBarSnapshots)
                    .run_if(any_with_component::<MenuTarget>),
            );
    }
}

fn sync_resolved(
    definitions: Query<&CommandDefinition>,
    contributions: Query<&MenuContribution>,
    keymaps: Query<&Keymap>,
    locales: Query<&ResolvedLocale>,
    contexts: Query<&CommandContext, Without<MenuTarget>>,
    mut targets: Query<(
        Entity,
        &MenuTarget,
        Option<&CommandContext>,
        Option<&mut ResolvedMenu>,
    )>,
    mut commands: Commands,
) {
    let fallback_context = CommandContext::default();
    let default_context = contexts.iter().next().unwrap_or(&fallback_context);
    let active_locale = locales
        .iter()
        .next()
        .map(|resolved| resolved.0.clone())
        .unwrap_or_else(Locale::preferred);
    let definitions: Vec<&CommandDefinition> = definitions.iter().collect();
    let contributions: Vec<&MenuContribution> = contributions.iter().collect();
    let keymap = keymaps.iter().next().map(|keymap| &keymap.0);
    for (entity, target, entity_context, existing) in &mut targets {
        let resolved = ResolvedMenu::from(MenuResolveInput {
            surface: target.surface,
            scope: &target.scope,
            definitions: &definitions,
            contributions: &contributions,
            keymap,
            context: entity_context.unwrap_or(default_context),
            locale: &active_locale,
            include_default_definitions: target.include_default_definitions,
            excluded_command_ids: &[],
        });
        if let Some(mut current) = existing {
            if *current != resolved {
                *current = resolved;
            }
        } else {
            commands.entity(entity).insert(resolved);
        }
    }
}

fn dispatch_selection(
    mut selections: MessageReader<MenuCommandSelected>,
    menus: Query<&ResolvedMenu>,
    mut invocations: MessageWriter<CommandInvocation>,
) {
    for selection in selections.read() {
        let matching_menu = menus
            .iter()
            .find(|menu| menu.surface == Some(selection.surface) && menu.scope == selection.scope);
        if let Some(menu) = matching_menu
            && !menu.items.iter().any(|item| {
                item.kind == ResolvedMenuItemKind::Command
                    && item.command_id == selection.command_id
                    && item.enabled
            })
        {
            continue;
        }
        invocations.write(CommandInvocation::new(
            selection.caller,
            selection.command_id.clone(),
        ));
    }
}
