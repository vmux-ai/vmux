use bevy_ecs::prelude::{Has, Or, Query, With};
use bevy_ecs::query::{QueryData, QueryFilter};
use vmux_api::command_bar::{
    CommandBarCommandEntry, CommandBarControl, CommandBarOpenEvent, CommandBarTab, OpenId,
};
use vmux_api::open_target::OpenTarget;
use vmux_i18n::{FormattedText, Locale, LocalizedText, TranslationValue};

use super::bar::{
    CommandBarContextSnapshot, CommandBarPagesSnapshot, CommandBarProjectRoots,
    CommandBarWorkSnapshot, ContributedAgentModels, ContributedAgentModes, ContributedCommand,
    ContributedPage, SortedContributedPages,
};
use super::definition::CommandDefinition;
use super::descriptor::LocalizedCommandName;
use super::menu::{
    CommandContext, MenuContribution, MenuResolveInput, MenuSurface, MenuTarget, ResolvedMenu,
    ResolvedMenuItemKind,
};
use super::shortcut::{Binding, Keymap};

#[derive(QueryData)]
pub struct CommandBarContribution {
    pub page: Option<&'static ContributedPage>,
    pub command: Option<&'static ContributedCommand>,
    pub definition: Option<&'static CommandDefinition>,
    pub contribution: Option<&'static MenuContribution>,
    pub keymap: Option<&'static Keymap>,
    pub context: Option<&'static CommandContext>,
    pub menu_target: Has<MenuTarget>,
    pub agent_models: Option<&'static ContributedAgentModels>,
    pub agent_modes: Option<&'static ContributedAgentModes>,
}

#[derive(QueryFilter)]
pub struct CommandBarContributionFilter {
    _any: Or<(
        With<ContributedPage>,
        With<ContributedCommand>,
        With<CommandDefinition>,
        With<MenuContribution>,
        With<Keymap>,
        With<CommandContext>,
        With<ContributedAgentModels>,
        With<ContributedAgentModes>,
    )>,
}

pub struct CommandBarOpenProjection {
    pub open_id: OpenId,
    pub native_windowed: bool,
    pub context: CommandBarContextSnapshot,
    pub url: String,
    pub pages: CommandBarPagesSnapshot,
    pub projects: CommandBarProjectRoots,
    pub work: CommandBarWorkSnapshot,
    pub locale: Locale,
    pub tabs: Vec<CommandBarTab>,
    pub target: Option<OpenTarget>,
}

pub struct ProjectedCommandBarOpen(pub CommandBarOpenEvent);

struct ProjectedCommandBarControls;

impl From<(&mut Vec<CommandBarControl>, &[&CommandDefinition], &Locale)>
    for ProjectedCommandBarControls
{
    fn from(
        (out, definitions, locale): (&mut Vec<CommandBarControl>, &[&CommandDefinition], &Locale),
    ) -> Self {
        let mut controls = Vec::new();
        for &definition in definitions {
            let Some(toolbar) = definition.toolbar else {
                continue;
            };
            let title = LocalizedCommandName::from((definition, locale.as_ref())).0;
            let label = title.rsplit(" > ").next().unwrap_or(&title).to_string();
            let shortcut = definition.shortcut_label.clone().unwrap_or_else(|| {
                Vec::<Binding>::from(definition)
                    .into_iter()
                    .next()
                    .map(|binding| binding.shortcut.to_string())
                    .unwrap_or_default()
            });
            let title = if shortcut.is_empty() {
                title
            } else {
                format!("{title} ({shortcut})")
            };
            let control = CommandBarControl {
                id: definition.id.clone(),
                label,
                title,
                icon: toolbar.icon,
            };
            controls.push((toolbar.rank, control));
        }
        controls.sort_by(|(lr, l), (rr, r)| lr.cmp(rr).then_with(|| l.id.cmp(&r.id)));
        out.extend(controls.into_iter().map(|(_, control)| control));
        Self
    }
}

struct ProjectedCommandBarCommands;

impl<'a>
    From<(
        &mut Vec<CommandBarCommandEntry>,
        MenuResolveInput<'a>,
        &[&ContributedCommand],
    )> for ProjectedCommandBarCommands
{
    fn from(
        (out, input, contributed_commands): (
            &mut Vec<CommandBarCommandEntry>,
            MenuResolveInput<'a>,
            &[&ContributedCommand],
        ),
    ) -> Self {
        let locale = input.locale;
        let resolved = ResolvedMenu::from(input);
        out.extend(
            resolved
                .items
                .into_iter()
                .filter(|item| item.kind == ResolvedMenuItemKind::Command && item.enabled)
                .map(|item| CommandBarCommandEntry {
                    id: item.command_id,
                    name: item.full_label,
                    shortcut: item.shortcut_label,
                }),
        );
        for command in contributed_commands {
            let args: Vec<_> = command
                .args
                .iter()
                .map(|(name, value)| (name.as_str(), TranslationValue::String(value)))
                .collect();
            out.push(CommandBarCommandEntry {
                id: command.id.clone(),
                name: String::from(FormattedText(locale, &command.message_id, &args)),
                shortcut: String::new(),
            });
        }
        Self
    }
}

impl
    From<(
        &Query<'_, '_, CommandBarContribution, CommandBarContributionFilter>,
        CommandBarOpenProjection,
    )> for ProjectedCommandBarOpen
{
    fn from(
        (sources, projection): (
            &Query<'_, '_, CommandBarContribution, CommandBarContributionFilter>,
            CommandBarOpenProjection,
        ),
    ) -> Self {
        let (
            mut contributed_pages,
            mut contributed_commands,
            mut definitions,
            mut menu_contributions,
        ) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
        let (mut keymap, mut active_context, mut agent_models, mut agent_modes) =
            (None, None, Vec::new(), Vec::new());
        for item in sources {
            contributed_pages.extend(item.page);
            contributed_commands.extend(item.command);
            definitions.extend(item.definition);
            menu_contributions.extend(item.contribution);
            keymap = keymap.or_else(|| item.keymap.map(|found| &found.0));
            if active_context.is_none() && !item.menu_target {
                active_context = item.context;
            }
            agent_models.extend(item.agent_models.map(|models| models.0.clone()));
            agent_modes.extend(item.agent_modes.map(|modes| modes.0.clone()));
        }
        let mut pages = Vec::with_capacity(projection.pages.pages.len());
        let mut superseded = Vec::new();
        for entry in &projection.pages.pages {
            let mut page = entry.page.clone();
            if let Some(id) = entry.title_message_id.as_deref() {
                page.title = String::from(LocalizedText(&projection.locale, id));
            }
            if let Some(command_id) = entry.replaces_command.as_deref() {
                page.shortcut = definitions
                    .iter()
                    .copied()
                    .find(|d| d.id == command_id)
                    .and_then(|d| {
                        d.shortcut_label.clone().or_else(|| {
                            Vec::<Binding>::from(d)
                                .first()
                                .map(|b| b.shortcut.to_string())
                        })
                    })
                    .unwrap_or_default();
                superseded.push(command_id);
            }
            pages.push(page);
        }
        pages.extend(SortedContributedPages::from(contributed_pages.into_iter()).0);
        agent_models.sort_by(|a, b| a.agent_key.cmp(&b.agent_key));
        agent_modes.sort_by(|a, b| a.agent_key.cmp(&b.agent_key));
        let fallback_context = CommandContext::default();
        let (mut commands, mut controls) = (Vec::new(), Vec::new());
        let _ = ProjectedCommandBarCommands::from((
            &mut commands,
            MenuResolveInput {
                surface: MenuSurface::CommandPalette,
                scope: "",
                definitions: &definitions,
                contributions: &menu_contributions,
                keymap,
                context: active_context.unwrap_or(&fallback_context),
                locale: &projection.locale,
                include_default_definitions: true,
                excluded_command_ids: &superseded,
            },
            contributed_commands.as_slice(),
        ));
        let _ = ProjectedCommandBarControls::from((
            &mut controls,
            definitions.as_slice(),
            &projection.locale,
        ));
        Self(CommandBarOpenEvent {
            open_id: projection.open_id,
            native_windowed: projection.native_windowed,
            url: projection.url,
            context_label: projection.context.label,
            tabs: projection.tabs,
            commands,
            controls,
            pages,
            work_dirs: projection.work.work_dirs,
            recent_files: projection.work.recent_files,
            projects: projection.projects.roots,
            search_engines: projection.work.search_engines,
            agent_models,
            agent_modes,
            target: projection.target,
            ..Default::default()
        })
    }
}
