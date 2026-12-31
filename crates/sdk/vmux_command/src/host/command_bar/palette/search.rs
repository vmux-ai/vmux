use super::{OpenVersion, OpenVersionAcceptFn, PaletteSnapshot};
use bevy_app::prelude::*;
use bevy_ecs::prelude::Commands;
use bevy_ecs::prelude::*;
use std::time::Duration;
use vmux_api::VmuxRoute;
use vmux_api::command_bar::{
    CommandBarUiState, CommandBarUiStatePatch, CommandPaletteDraftRequest,
    HistorySuggestionsRequest, HistorySuggestionsResponse, PathCompleteRequest,
    PathCompleteResponse,
};
use vmux_ecs::search::{Cancel, Ready, Request, SearchPlugin, State};
use vmux_ecs::{UiEvent, UiStateWrite};
use vmux_manifest::command::{HostsLauncher, RendersLauncherPanel};

const COMPLETION_DEBOUNCE: Duration = Duration::from_millis(60);
const HISTORY_DEBOUNCE: Duration = Duration::from_millis(300);
const HISTORY_SUGGESTION_LIMIT: u32 = 5;

pub(super) struct PaletteSearchPlugin;

impl Plugin for PaletteSearchPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            SearchPlugin::<CompletionSearch>::new(COMPLETION_DEBOUNCE),
            SearchPlugin::<HistorySearch>::new(HISTORY_DEBOUNCE),
        ))
        .add_observer(update)
        .add_observer(receive_files)
        .add_observer(receive_history)
        .add_observer(request_files)
        .add_observer(request_history)
        .add_systems(PreUpdate, attach);
    }
}

pub(super) struct CompletionSearch;

pub(super) struct HistorySearch;

#[derive(Component, Default)]
pub(super) struct PaletteSearch {
    open: OpenVersion,
    start: bool,
    query: String,
}

struct HistoryQuery<'a>(&'a str);

impl<'a> From<HistoryQuery<'a>> for Option<&'a str> {
    fn from(query: HistoryQuery<'a>) -> Self {
        let trimmed = query.0.trim();
        if trimmed.is_empty()
            || trimmed.starts_with('>')
            || trimmed.starts_with('/')
            || trimmed.starts_with('~')
            || VmuxRoute::try_from(trimmed).is_ok()
            || trimmed.starts_with("file:")
        {
            return None;
        }
        Some(trimmed)
    }
}

fn attach(
    pages: Populated<
        Entity,
        (
            Or<(With<RendersLauncherPanel>, With<HostsLauncher>)>,
            Without<PaletteSearch>,
        ),
    >,
    mut commands: Commands,
) {
    for page in &pages {
        commands.entity(page).insert((
            PaletteSearch::default(),
            State::<CompletionSearch>::default(),
            State::<HistorySearch>::default(),
        ));
    }
}

fn update(
    trigger: On<UiEvent<CommandPaletteDraftRequest>>,
    mut palettes: Query<(&mut PaletteSearch, &mut PaletteSnapshot)>,
    mut commands: Commands,
) {
    let target = trigger.event().page;
    let request = &trigger.event().payload;
    let Ok((mut search, mut snapshot)) = palettes.get_mut(target) else {
        return;
    };
    let Some(opened) = OpenVersionAcceptFn::from(&mut search.open)(request.open_id) else {
        return;
    };
    if opened {
        search.query.clear();
        commands.trigger(Cancel::<CompletionSearch>::from(target));
        commands.trigger(Cancel::<HistorySearch>::from(target));
        snapshot.open_id = request.open_id;
        snapshot.completions.clear();
        snapshot.completions_partial = false;
        snapshot.completions_total = 0;
        snapshot.history.clear();
    }
    search.start = request.start;
    if !opened && search.query == request.query {
        return;
    }
    search.query.clone_from(&request.query);
    if let Some(query) = Option::<String>::from(super::rows::PaletteQuery(&search.query)) {
        commands.trigger(Request::<CompletionSearch>::from((target, query)));
    } else {
        commands.trigger(Cancel::<CompletionSearch>::from(target));
        snapshot.completions.clear();
        snapshot.completions_partial = false;
        snapshot.completions_total = 0;
    }
    snapshot.history.clear();
    if search.start {
        commands.trigger(Cancel::<HistorySearch>::from(target));
        return;
    }
    if let Some(query) = Option::<&str>::from(HistoryQuery(&search.query)) {
        commands.trigger(Request::<HistorySearch>::from((target, query.to_string())));
    } else {
        commands.trigger(Cancel::<HistorySearch>::from(target));
    }
}

fn receive_files(
    trigger: On<UiStateWrite<CommandBarUiState>>,
    mut palettes: Query<(&State<CompletionSearch>, &mut PaletteSnapshot)>,
) {
    let Some(response) =
        <CommandBarUiStatePatch as vmux_api::UiStatePatch<PathCompleteResponse>>::payload(
            &trigger.event().update,
        )
    else {
        return;
    };
    let Ok((search, mut snapshot)) = palettes.get_mut(trigger.event().webview) else {
        return;
    };
    if response.request_id == 0 || search.revision != response.request_id {
        return;
    }
    snapshot.completions.clone_from(&response.completions);
    snapshot.completions_partial = response.truncated;
    snapshot.completions_total = response.total;
}

fn receive_history(
    trigger: On<UiStateWrite<CommandBarUiState>>,
    mut palettes: Query<(&State<HistorySearch>, &mut PaletteSnapshot)>,
) {
    let Some(response) = <CommandBarUiStatePatch as vmux_api::UiStatePatch<
        HistorySuggestionsResponse,
    >>::payload(&trigger.event().update) else {
        return;
    };
    let Ok((search, mut snapshot)) = palettes.get_mut(trigger.event().webview) else {
        return;
    };
    if response.request_id == 0 || search.revision != response.request_id {
        return;
    }
    snapshot.history.clone_from(&response.entries);
}

fn request_files(trigger: On<Ready<CompletionSearch>>, mut commands: Commands) {
    let ready = trigger.event();
    commands.trigger(UiEvent {
        page: ready.target,
        payload: PathCompleteRequest {
            request_id: ready.revision,
            query: ready.query.clone(),
        },
    });
}

fn request_history(trigger: On<Ready<HistorySearch>>, mut commands: Commands) {
    let ready = trigger.event();
    commands.trigger(UiEvent {
        page: ready.target,
        payload: HistorySuggestionsRequest {
            query: ready.query.clone(),
            limit: HISTORY_SUGGESTION_LIMIT,
            request_id: ready.revision,
        },
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use vmux_api::command_bar::{OpenId, PathEntry};
    use vmux_ecs::time::TimePlugin;

    #[test]
    fn history_only_queries_page_like_text() {
        assert_eq!(Option::from(HistoryQuery("rust docs")), Some("rust docs"));
        assert_eq!(
            Option::from(HistoryQuery("example.com")),
            Some("example.com")
        );
        assert_eq!(Option::<&str>::from(HistoryQuery("")), None);
        assert_eq!(Option::<&str>::from(HistoryQuery("> close")), None);
        assert_eq!(Option::<&str>::from(HistoryQuery("/usr/bin")), None);
        assert_eq!(Option::<&str>::from(HistoryQuery("~/notes")), None);
        assert_eq!(Option::<&str>::from(HistoryQuery("vmux://settings/")), None);
        assert_eq!(Option::<&str>::from(HistoryQuery("file:///tmp/a")), None);
    }

    #[test]
    fn typing_keeps_file_rows_until_the_replacement_arrives() {
        let mut app = App::new();
        app.add_plugins((
            bevy_app::TaskPoolPlugin::default(),
            TimePlugin,
            PaletteSearchPlugin,
        ));
        let page = app
            .world_mut()
            .spawn((RendersLauncherPanel, PaletteSnapshot::default()))
            .id();
        app.update();

        app.world_mut().trigger(UiEvent {
            page,
            payload: CommandPaletteDraftRequest {
                open_id: OpenId(1),
                query: "@main".to_string(),
                start: false,
            },
        });
        app.world_mut()
            .get_mut::<PaletteSnapshot>(page)
            .unwrap()
            .completions = vec![PathEntry {
            name: "main.rs".to_string(),
            full_path: "/repo/src/main.rs".to_string(),
            ..Default::default()
        }];

        app.world_mut().trigger(UiEvent {
            page,
            payload: CommandPaletteDraftRequest {
                open_id: OpenId(1),
                query: "@main.r".to_string(),
                start: false,
            },
        });

        assert_eq!(
            app.world()
                .get::<PaletteSnapshot>(page)
                .unwrap()
                .completions[0]
                .full_path,
            "/repo/src/main.rs"
        );
    }
}
