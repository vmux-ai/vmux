use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
#[cfg(test)]
use vmux_ecs::UiEvent;
use vmux_ecs::UiIpcEventPlugin;
pub use vmux_ecs::event::GlobalSearchRequest;
use vmux_ecs::event::{
    ExplorerGoto, ExplorerSearchClear, ExplorerSearchCollapseAll, ExplorerSearchDraftRequest,
    ExplorerSearchFile, ExplorerSearchGroupToggle, ExplorerSearchOpen,
};

mod execution;
mod input;

pub(super) struct SearchPlugin;

impl Plugin for SearchPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            UiIpcEventPlugin::<(
                ExplorerGoto,
                ExplorerSearchOpen,
                ExplorerSearchGroupToggle,
                ExplorerSearchCollapseAll,
                ExplorerSearchClear,
                ExplorerSearchDraftRequest,
            )>::default(),
            execution::ExecutionPlugin,
            input::InputPlugin,
        ));
    }
}

#[derive(EntityEvent)]
pub(crate) struct ExplorerSearchRunRequest {
    #[event_target]
    pub(crate) entity: Entity,
    pub(crate) generation: u64,
    pub(crate) query: String,
    pub(crate) regex: bool,
    pub(crate) case_sensitive: bool,
    pub(crate) whole_word: bool,
}

#[derive(EntityEvent)]
pub(crate) struct ExplorerSearchCancelRequest {
    #[event_target]
    pub(crate) entity: Entity,
}

#[derive(EntityEvent)]
pub(crate) struct ExplorerSearchCompleted {
    #[event_target]
    pub(crate) entity: Entity,
    pub(crate) generation: u64,
    pub(crate) root: String,
    pub(crate) query: String,
    pub(crate) regex: bool,
    pub(crate) case_sensitive: bool,
    pub(crate) whole_word: bool,
    pub(crate) files: Vec<ExplorerSearchFile>,
    pub(crate) capped: bool,
}

#[derive(Component, Default, Clone, PartialEq, Eq)]
pub(crate) struct ExplorerSearchQuery {
    pub(crate) query: String,
    pub(crate) regex: bool,
    pub(crate) case_sensitive: bool,
    pub(crate) whole_word: bool,
    pub(crate) generation: u64,
}

struct ExplorerSearchQueryOps<'a>(&'a ExplorerSearchQuery);

impl ExplorerSearchQueryOps<'_> {
    fn matches_form(
        &self,
        query: &str,
        regex: bool,
        case_sensitive: bool,
        whole_word: bool,
    ) -> bool {
        self.0.query == query
            && self.0.regex == regex
            && self.0.case_sensitive == case_sensitive
            && self.0.whole_word == whole_word
    }
}

struct ExplorerSearchQueryMut<'a>(&'a mut ExplorerSearchQuery);

impl ExplorerSearchQueryMut<'_> {
    fn set_form(
        &mut self,
        query: String,
        regex: bool,
        case_sensitive: bool,
        whole_word: bool,
    ) -> u64 {
        self.0.query = query;
        self.0.regex = regex;
        self.0.case_sensitive = case_sensitive;
        self.0.whole_word = whole_word;
        self.advance()
    }

    fn clear(&mut self) -> u64 {
        self.0.query.clear();
        self.0.regex = false;
        self.0.case_sensitive = false;
        self.0.whole_word = false;
        self.advance()
    }

    fn advance(&mut self) -> u64 {
        self.0.generation = self.0.generation.wrapping_add(1).max(1);
        self.0.generation
    }
}

#[derive(Component, Default, Clone)]
struct ExplorerSearchResults {
    root: String,
    files: Vec<ExplorerSearchFile>,
    capped: bool,
    collapsed: Vec<String>,
    opened: String,
}

#[derive(Component)]
struct GlobalSearchDirty;

#[derive(Component)]
struct PendingGlobalSearch {
    request: GlobalSearchRequest,
    retries_left: u8,
}

impl PendingGlobalSearch {
    const RETRY_LIMIT: u8 = 120;

    fn new(request: GlobalSearchRequest) -> Self {
        Self {
            request,
            retries_left: Self::RETRY_LIMIT,
        }
    }
}

struct PendingGlobalSearchMut<'a>(&'a mut PendingGlobalSearch);

impl PendingGlobalSearchMut<'_> {
    fn retry(&mut self) -> bool {
        self.0.retries_left = self.0.retries_left.saturating_sub(1);
        self.0.retries_left > 0
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::contract::ContractPlugin;
    use crate::host::editor::FileView;
    use crate::host::explorer::ExplorerPanelDefaults;
    use crate::host::explorer::panel::StackExplorerVisibility;
    use bevy_cef::prelude::Browsers;
    use bevy_ecs::message::Messages;
    use vmux_ecs::event::ExplorerSearchRequest;

    use crate::lsp::manager::LspGoto;

    #[test]
    fn global_search_opens_only_the_target_stack_explorer() {
        let mut app = App::new();
        app.world_mut().spawn(ExplorerPanelDefaults {
            default_visible: false,
            width: 240,
            loaded: true,
        });
        app.add_plugins((
            (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
            ContractPlugin,
            SearchPlugin,
        ));
        app.world_mut().insert_non_send(Browsers::default());
        let first_stack = app
            .world_mut()
            .spawn(StackExplorerVisibility { visible: false })
            .id();
        let second_stack = app
            .world_mut()
            .spawn(StackExplorerVisibility { visible: false })
            .id();
        let target = PathBuf::from("/project/a.rs");
        let first = app
            .world_mut()
            .spawn((
                FileView {
                    path: target.clone(),
                },
                ChildOf(first_stack),
            ))
            .id();
        let second = app
            .world_mut()
            .spawn((
                FileView {
                    path: PathBuf::from("/project/b.rs"),
                },
                ChildOf(second_stack),
            ))
            .id();
        app.world_mut()
            .resource_mut::<Messages<GlobalSearchRequest>>()
            .write(GlobalSearchRequest {
                target_path: target,
                root: "/project".to_string(),
                query: "needle".to_string(),
                regex: false,
                case_sensitive: false,
                whole_word: false,
                files: Vec::new(),
                capped: false,
            });
        app.update();

        assert!(
            app.world()
                .get::<StackExplorerVisibility>(first_stack)
                .unwrap()
                .visible
        );
        assert!(
            !app.world()
                .get::<StackExplorerVisibility>(second_stack)
                .unwrap()
                .visible
        );
        assert!(app.world().get::<ExplorerSearchResults>(first).is_some());
        assert!(app.world().get::<ExplorerSearchResults>(second).is_none());
        assert_eq!(
            app.world_mut()
                .query::<&PendingGlobalSearch>()
                .iter(app.world())
                .count(),
            0
        );
    }

    #[test]
    fn global_search_waits_as_a_request_entity_for_its_target() {
        let mut app = App::new();
        app.world_mut().spawn(ExplorerPanelDefaults {
            default_visible: false,
            width: 240,
            loaded: true,
        });
        app.add_plugins((
            (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
            ContractPlugin,
            SearchPlugin,
        ));
        app.world_mut().insert_non_send(Browsers::default());
        let target = PathBuf::from("/project/later.rs");
        app.world_mut()
            .resource_mut::<Messages<GlobalSearchRequest>>()
            .write(GlobalSearchRequest {
                target_path: target.clone(),
                root: "/project".to_string(),
                query: "needle".to_string(),
                regex: false,
                case_sensitive: false,
                whole_word: false,
                files: Vec::new(),
                capped: false,
            });
        app.update();

        assert_eq!(
            app.world_mut()
                .query::<&PendingGlobalSearch>()
                .iter(app.world())
                .count(),
            1
        );

        let stack = app
            .world_mut()
            .spawn(StackExplorerVisibility { visible: false })
            .id();
        let view = app
            .world_mut()
            .spawn((FileView { path: target }, ChildOf(stack)))
            .id();
        app.update();

        assert!(app.world().get::<ExplorerSearchResults>(view).is_some());
        assert_eq!(
            app.world_mut()
                .query::<&PendingGlobalSearch>()
                .iter(app.world())
                .count(),
            0
        );
    }

    #[test]
    fn stale_completed_search_generation_is_refused() {
        let mut app = App::new();
        app.world_mut().spawn(ExplorerPanelDefaults {
            default_visible: false,
            width: 240,
            loaded: true,
        });
        app.add_plugins((
            (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
            ContractPlugin,
            SearchPlugin,
        ));
        app.world_mut().insert_non_send(Browsers::default());
        let view = app
            .world_mut()
            .spawn(FileView {
                path: PathBuf::from("/project/a.rs"),
            })
            .id();
        app.world_mut().trigger(UiEvent {
            page: view,
            payload: ExplorerSearchRequest {
                query: "first".to_string(),
                regex: false,
                case_sensitive: false,
                whole_word: false,
            },
        });
        app.world_mut().flush();
        let first_generation = app
            .world()
            .get::<ExplorerSearchQuery>(view)
            .unwrap()
            .generation;
        app.world_mut().trigger(UiEvent {
            page: view,
            payload: ExplorerSearchClear,
        });
        app.world_mut().trigger(ExplorerSearchCompleted {
            entity: view,
            generation: first_generation,
            root: "/project".to_string(),
            query: "first".to_string(),
            regex: false,
            case_sensitive: false,
            whole_word: false,
            files: vec![ExplorerSearchFile {
                path: "/project/a.rs".to_string(),
                matches: Vec::new(),
                capped: false,
            }],
            capped: false,
        });
        assert!(app.world().get::<ExplorerSearchResults>(view).is_none());
    }

    #[test]
    fn explorer_goto_writes_lsp_goto_message() {
        let mut app = App::new();
        app.add_plugins((
            (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
            SearchPlugin,
        ))
        .add_message::<LspGoto>();
        let entity = app
            .world_mut()
            .spawn(FileView {
                path: PathBuf::from("/x.rs"),
            })
            .id();
        app.world_mut().trigger(UiEvent {
            page: entity,
            payload: ExplorerGoto {
                path: "/x.rs".to_string(),
                line: 12,
            },
        });
        let mut messages = app.world_mut().resource_mut::<Messages<LspGoto>>();
        let received: Vec<_> = messages.drain().collect();
        assert_eq!(received.len(), 1);
        assert_eq!(received[0].line, 12);
        assert_eq!(received[0].path, PathBuf::from("/x.rs"));
    }

    #[test]
    fn global_search_replaces_existing_different_query() {
        let mut app = App::new();
        app.world_mut().spawn(ExplorerPanelDefaults {
            default_visible: false,
            width: 240,
            loaded: true,
        });
        app.add_plugins((
            (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
            ContractPlugin,
            SearchPlugin,
        ));
        app.world_mut().insert_non_send(Browsers::default());
        let target = PathBuf::from("/project/a.rs");
        let view = app
            .world_mut()
            .spawn((
                FileView {
                    path: target.clone(),
                },
                ExplorerSearchQuery {
                    query: "old".to_string(),
                    regex: false,
                    case_sensitive: false,
                    whole_word: false,
                    generation: 1,
                },
            ))
            .id();
        app.world_mut()
            .resource_mut::<Messages<GlobalSearchRequest>>()
            .write(GlobalSearchRequest {
                target_path: target,
                root: "/project".to_string(),
                query: "new".to_string(),
                regex: true,
                case_sensitive: true,
                whole_word: false,
                files: Vec::new(),
                capped: false,
            });
        app.update();

        let query = app.world().get::<ExplorerSearchQuery>(view).unwrap();
        assert_eq!(query.query, "new");
        assert!(query.regex);
        assert!(query.case_sensitive);
        assert_eq!(query.generation, 2);
        assert!(app.world().get::<ExplorerSearchResults>(view).is_some());
    }
}
