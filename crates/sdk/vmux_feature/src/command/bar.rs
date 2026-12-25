use bevy_ecs::prelude::{Component, Entity, EntityEvent, Message};
use vmux_api::command_bar::{
    CommandBarPage, CommandBarPickRow, CommandBarPicker, CommandBarRecentFile, CommandBarWorkDir,
    SearchEngine,
};

pub type CommandBarState = vmux_ecs::UiState<vmux_api::command_bar::CommandBarUiState>;

#[derive(EntityEvent)]
pub struct CommandBarDismiss {
    #[event_target]
    pub webview: Entity,
    pub restore_keyboard: bool,
}

impl CommandBarDismiss {
    pub fn new(webview: Entity, restore_keyboard: bool) -> Self {
        Self {
            webview,
            restore_keyboard,
        }
    }
}

#[derive(Message, Clone, Debug, Default, PartialEq, Eq)]
pub struct CommandBarOpenRequest {
    pub query: Option<String>,
    pub picker: Option<CommandBarPicker>,
    pub picks: Vec<CommandBarPickRow>,
    pub picker_label: String,
    pub picker_placeholder: String,
    pub picker_typed: bool,
    pub picker_numbered: bool,
    pub replace_active_stack: bool,
    pub keep_open: bool,
}

impl CommandBarOpenRequest {
    pub fn query(query: impl Into<String>) -> Self {
        Self {
            query: Some(query.into()),
            keep_open: true,
            ..Default::default()
        }
    }

    pub fn picker_with(
        picker: CommandBarPicker,
        picks: Vec<CommandBarPickRow>,
        label: impl Into<String>,
        placeholder: impl Into<String>,
        typed: bool,
        numbered: bool,
    ) -> Self {
        Self {
            query: Some(String::new()),
            picker: Some(picker),
            picks,
            picker_label: label.into(),
            picker_placeholder: placeholder.into(),
            picker_typed: typed,
            picker_numbered: numbered,
            keep_open: true,
            ..Default::default()
        }
    }
}

#[derive(Component, Default, Clone, Debug, PartialEq)]
pub struct CommandBarWorkspaceSnapshot {
    pub stack: Option<Entity>,
    pub pane: Option<Entity>,
    pub tabs: Vec<vmux_api::command_bar::CommandBarTab>,
    pub stack_count: usize,
    pub project_root: Option<String>,
}

#[derive(Component, Default, Clone, Debug, PartialEq)]
pub struct CommandBarProjectRoots {
    pub roots: Vec<String>,
    pub active: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SortedContributedPages(pub Vec<CommandBarPage>);

impl<'a, I> From<I> for SortedContributedPages
where
    I: IntoIterator<Item = &'a ContributedPage>,
{
    fn from(pages: I) -> Self {
        let mut collected: Vec<&ContributedPage> = pages.into_iter().collect();
        collected.sort_by(|a, b| a.rank.cmp(&b.rank).then_with(|| a.id.cmp(&b.id)));
        Self(
            collected
                .into_iter()
                .map(|entry| entry.page.clone())
                .collect(),
        )
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ContributedPromptUrl(pub Option<String>);

impl<'a, I> From<(I, Option<&str>)> for ContributedPromptUrl
where
    I: IntoIterator<Item = &'a ContributedPage>,
{
    fn from((pages, requested): (I, Option<&str>)) -> Self {
        let mut collected: Vec<&ContributedPage> = pages.into_iter().collect();
        if let Some(requested) = requested
            && collected.iter().any(|entry| entry.page.url == requested)
        {
            return Self(Some(requested.to_string()));
        }
        collected.sort_by(|a, b| a.rank.cmp(&b.rank).then_with(|| a.id.cmp(&b.id)));
        Self(collected.first().map(|entry| entry.page.url.clone()))
    }
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct ContributedPage {
    pub id: String,
    pub page: CommandBarPage,
    pub rank: usize,
}

#[derive(Component, Clone, Debug, PartialEq)]
pub struct ContributedAgentModels(pub vmux_api::command_bar::AgentModels);

#[derive(Component, Clone, Debug, PartialEq)]
pub struct ContributedAgentModes(pub vmux_api::command_bar::AgentModes);

#[derive(Component, Clone, Debug)]
pub struct ContributedCommand {
    pub id: String,
    pub message_id: String,
    pub args: Vec<(String, String)>,
}

#[derive(Component, Clone, Debug)]
pub struct ClaimedUrl(pub String);

#[derive(Component, Default, Clone, Debug, PartialEq)]
pub struct CommandBarContextSnapshot {
    pub label: String,
}

#[derive(Component, Default, Clone, Debug)]
pub struct CommandBarPagesSnapshot {
    pub pages: Vec<RegisteredPage>,
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct RegisteredPage {
    pub page: CommandBarPage,
    pub title_message_id: Option<String>,
    pub replaces_command: Option<String>,
}

#[derive(Component, Default, Clone, Debug)]
pub struct CommandBarWorkSnapshot {
    pub work_dirs: Vec<CommandBarWorkDir>,
    pub recent_files: Vec<CommandBarRecentFile>,
    pub search_engines: Vec<SearchEngine>,
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct CommandBarWorkDirectory(pub String);

#[cfg(test)]
mod tests {
    use super::*;
    use bevy_ecs::prelude::*;
    use bevy_ecs::system::RunSystemOnce;

    impl ContributedPage {
        fn ranked(url: &str, rank: usize) -> Self {
            Self {
                id: url.to_string(),
                rank,
                page: CommandBarPage {
                    url: url.to_string(),
                    prompt_target: true,
                    ..Default::default()
                },
            }
        }

        fn prompt_url_among(pages: Vec<Self>, requested: Option<&str>) -> Option<String> {
            let mut world = World::new();
            for page in pages {
                world.spawn(page);
            }
            let requested = requested.map(str::to_string);
            world
                .run_system_once(move |pages: Query<&ContributedPage>| {
                    ContributedPromptUrl::from((pages.iter(), requested.as_deref())).0
                })
                .expect("prompt_url system runs")
        }
    }

    #[test]
    fn prompt_goes_to_the_lowest_ranked_page() {
        let pages = vec![
            ContributedPage::ranked("vmux://sessions/claude", 1),
            ContributedPage::ranked("vmux://sessions/codex/cli", 0),
        ];

        assert_eq!(
            ContributedPage::prompt_url_among(pages, None).as_deref(),
            Some("vmux://sessions/codex/cli")
        );
    }

    #[test]
    fn prompt_honours_a_listed_request_and_ignores_a_stale_one() {
        let pages = || {
            vec![
                ContributedPage::ranked("vmux://sessions/codex/cli", 0),
                ContributedPage::ranked("vmux://sessions/claude", 1),
            ]
        };

        assert_eq!(
            ContributedPage::prompt_url_among(pages(), Some("vmux://sessions/claude")).as_deref(),
            Some("vmux://sessions/claude")
        );
        assert_eq!(
            ContributedPage::prompt_url_among(pages(), Some("vmux://sessions/uninstalled"))
                .as_deref(),
            Some("vmux://sessions/codex/cli")
        );
    }

    #[test]
    fn prompt_refuses_when_no_page_accepts_one() {
        assert_eq!(ContributedPage::prompt_url_among(Vec::new(), None), None);
    }

    impl ContributedCommand {
        fn named(id: &str) -> Self {
            Self {
                id: id.to_string(),
                message_id: "command-test-row".to_string(),
                args: Vec::new(),
            }
        }
    }

    #[test]
    fn one_contributor_rebuilding_leaves_the_others_rows() {
        let mut world = World::new();
        let first_owner = world.spawn_empty().id();
        let second_owner = world.spawn_empty().id();
        world.spawn((ChildOf(first_owner), ContributedCommand::named("first")));
        world.spawn((ChildOf(second_owner), ContributedCommand::named("second")));

        world
            .run_system_once(
                move |mine: Query<(Entity, &ChildOf), With<ContributedCommand>>,
                      mut commands: Commands| {
                    for (entity, parent) in mine.iter() {
                        if parent.parent() == first_owner {
                            commands.entity(entity).despawn();
                        }
                    }
                    commands.spawn((
                        ChildOf(first_owner),
                        ContributedCommand::named("first-again"),
                    ));
                },
            )
            .expect("republish runs");

        let ids = world
            .run_system_once(|commands: Query<&ContributedCommand>| {
                let mut ids: Vec<String> = commands.iter().map(|row| row.id.clone()).collect();
                ids.sort();
                ids
            })
            .expect("read runs");
        assert_eq!(ids, ["first-again", "second"]);
    }
}
