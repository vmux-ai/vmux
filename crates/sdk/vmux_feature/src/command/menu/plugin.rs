use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_i18n::Locale;

use super::{
    CommandContext, MenuCommandSelected, MenuContribution, MenuResolveInput, MenuSurface,
    MenuTarget, ResolvedMenu, ResolvedMenuItemKind,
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

#[derive(SystemParam)]
pub struct MenuResolver<'w, 's> {
    definitions: Query<'w, 's, (Entity, &'static CommandDefinition)>,
    contributions: Query<'w, 's, &'static MenuContribution>,
    keymaps: Query<'w, 's, &'static Keymap>,
    locale: Query<'w, 's, &'static ResolvedLocale>,
    context: Query<'w, 's, &'static CommandContext, Without<MenuTarget>>,
}

impl MenuResolver<'_, '_> {
    pub fn resolved_locale(&self) -> Locale {
        self.locale
            .iter()
            .next()
            .map(|resolved| resolved.0.clone())
            .unwrap_or_else(Locale::preferred)
    }

    pub fn command_entity(&self, command_id: &str) -> Option<Entity> {
        self.definitions.iter().find_map(|(entity, definition)| {
            (definition.id == command_id
                || definition.aliases.iter().any(|alias| alias == command_id))
            .then_some(entity)
        })
    }

    pub fn definitions(&self) -> impl Iterator<Item = &CommandDefinition> + '_ {
        self.definitions.iter().map(|(_, def)| def)
    }

    pub fn resolve(
        &self,
        surface: MenuSurface,
        scope: &str,
        context: Option<&CommandContext>,
        locale: Option<&Locale>,
    ) -> ResolvedMenu {
        self.resolve_excluding(surface, scope, &[], context, locale)
    }

    pub fn resolve_excluding(
        &self,
        surface: MenuSurface,
        scope: &str,
        excluded: &[&str],
        context: Option<&CommandContext>,
        locale: Option<&Locale>,
    ) -> ResolvedMenu {
        let include_defaults = matches!(
            surface,
            MenuSurface::NativeBar | MenuSurface::CommandPalette
        );
        self.build_resolved(
            MenuTarget {
                surface,
                scope: scope.to_string(),
                include_default_definitions: include_defaults,
            },
            excluded,
            context,
            locale,
        )
    }

    fn build_resolved(
        &self,
        target: MenuTarget,
        excluded_command_ids: &[&str],
        context: Option<&CommandContext>,
        locale: Option<&Locale>,
    ) -> ResolvedMenu {
        let fallback_context = CommandContext::default();
        let active_context = context
            .or_else(|| self.context.iter().next())
            .unwrap_or(&fallback_context);
        let fallback_locale = self.resolved_locale();
        let active_locale = locale.unwrap_or(&fallback_locale);
        let definitions: Vec<&CommandDefinition> =
            self.definitions.iter().map(|(_, def)| def).collect();
        let contributions: Vec<&MenuContribution> = self.contributions.iter().collect();
        let keymap = self.keymaps.iter().next().map(|keymap| &keymap.0);

        ResolvedMenu::from(MenuResolveInput {
            surface: target.surface,
            scope: &target.scope,
            definitions: &definitions,
            contributions: &contributions,
            keymap,
            context: active_context,
            locale: active_locale,
            include_default_definitions: target.include_default_definitions,
            excluded_command_ids,
        })
    }
}

fn sync_resolved(
    resolver: MenuResolver,
    mut targets: Query<(
        Entity,
        &MenuTarget,
        Option<&CommandContext>,
        Option<&mut ResolvedMenu>,
    )>,
    mut commands: Commands,
) {
    for (entity, target, entity_context, existing) in &mut targets {
        let resolved = resolver.build_resolved(target.clone(), &[], entity_context, None);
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
