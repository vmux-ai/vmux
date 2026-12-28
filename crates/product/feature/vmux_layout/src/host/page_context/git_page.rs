use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_contract::git_url::{IsGitPageUrl, ParsedGitUrl};
use vmux_ecs::page::{PageActivated, PageReady};
use vmux_ecs::{PageMetadata, UiPageReady, UiState, UiStateWrite};
use vmux_git::state::{PageContext, RepositoryUiState};

use crate::cef::Browser;
use crate::page_slot::{Current, Transition};
use crate::stack::Stack;
use crate::warm_page::WarmPageSpare;

use super::Context;

pub(super) struct GitPagePlugin;

impl Plugin for GitPagePlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(on_ready)
            .add_observer(on_activated)
            .add_systems(Update, sync)
            .add_systems(Update, bootstrap);
    }
}

fn bootstrap(
    pages: Populated<
        (Entity, Option<&UiState<RepositoryUiState>>),
        (With<Browser>, With<PageReady>),
    >,
    owners: Query<(Entity, Option<&Current>, Option<&Transition>), With<Stack>>,
    workspace: Context,
    spares: Query<(), With<WarmPageSpare>>,
    metadata: Query<&PageMetadata>,
    mut commands: Commands,
) {
    for (webview, state) in &pages {
        let owner = owners.iter().find_map(|(entity, current, transition)| {
            (current.is_some_and(|current| current.surface == Some(webview))
                || transition.is_some_and(|transition| transition.incoming == webview))
            .then_some(entity)
        });
        if (spares.contains(webview) && owner.is_none())
            || (owner.is_none() && workspace.tab(webview).is_none())
        {
            continue;
        }
        let Ok(page) = metadata.get(webview) else {
            continue;
        };
        if !IsGitPageUrl::from(page.url.as_str()).0 {
            continue;
        }
        let Some(path) = ParsedGitUrl::from(page.url.as_str())
            .path
            .or_else(|| workspace.directory(owner.unwrap_or(webview)))
        else {
            continue;
        };
        let expected = PageContext {
            working_directory: path.to_string_lossy().to_string(),
            page_url: page.url.clone(),
        };
        let current = state
            .and_then(|state| state.retained.as_ref())
            .and_then(|state| state.context.as_ref());
        if current.is_some_and(|current| {
            current.working_directory == expected.working_directory
                && current.page_url == expected.page_url
        }) {
            continue;
        }
        commands.trigger(UiStateWrite::<RepositoryUiState>::from_event(
            webview, &expected,
        ));
    }
}

fn on_ready(
    trigger: On<UiPageReady>,
    owners: Query<(Entity, Option<&Current>, Option<&Transition>), With<Stack>>,
    workspace: Context,
    spares: Query<(), With<WarmPageSpare>>,
    metadata: Query<&PageMetadata>,
    mut commands: Commands,
) {
    let webview = trigger.event().page;
    let owner = owners.iter().find_map(|(entity, current, transition)| {
        (current.is_some_and(|current| current.surface == Some(webview))
            || transition.is_some_and(|transition| transition.incoming == webview))
        .then_some(entity)
    });
    if (spares.contains(webview) && owner.is_none())
        || (owner.is_none() && workspace.tab(webview).is_none())
    {
        return;
    }
    let Ok(page) = metadata.get(webview) else {
        return;
    };
    if !IsGitPageUrl::from(page.url.as_str()).0 {
        return;
    }
    let Some(path) = ParsedGitUrl::from(page.url.as_str())
        .path
        .or_else(|| workspace.directory(owner.unwrap_or(webview)))
    else {
        return;
    };
    let context = PageContext {
        working_directory: path.to_string_lossy().to_string(),
        page_url: page.url.clone(),
    };
    commands.trigger(UiStateWrite::<RepositoryUiState>::from_event(
        webview, &context,
    ));
}

fn on_activated(
    trigger: On<PageActivated>,
    owners: Query<(Entity, Option<&Current>, Option<&Transition>), With<Stack>>,
    workspace: Context,
    metadata: Query<&PageMetadata>,
    mut commands: Commands,
) {
    let webview = trigger.event().webview;
    let owner = owners.iter().find_map(|(entity, current, transition)| {
        (current.is_some_and(|current| current.surface == Some(webview))
            || transition.is_some_and(|transition| transition.incoming == webview))
        .then_some(entity)
    });
    if owner.is_none() && workspace.tab(webview).is_none() {
        return;
    }
    let Ok(page) = metadata.get(webview) else {
        return;
    };
    if !IsGitPageUrl::from(page.url.as_str()).0 {
        return;
    }
    let Some(path) = ParsedGitUrl::from(page.url.as_str())
        .path
        .or_else(|| workspace.directory(owner.unwrap_or(webview)))
    else {
        return;
    };
    let context = PageContext {
        working_directory: path.to_string_lossy().to_string(),
        page_url: page.url.clone(),
    };
    commands.trigger(UiStateWrite::<RepositoryUiState>::from_event(
        webview, &context,
    ));
}

fn sync(
    pages: Populated<Entity, (With<Browser>, Changed<PageMetadata>)>,
    owners: Query<(Entity, Option<&Current>, Option<&Transition>), With<Stack>>,
    workspace: Context,
    spares: Query<(), With<WarmPageSpare>>,
    metadata: Query<&PageMetadata>,
    mut commands: Commands,
) {
    for webview in &pages {
        let owner = owners.iter().find_map(|(entity, current, transition)| {
            (current.is_some_and(|current| current.surface == Some(webview))
                || transition.is_some_and(|transition| transition.incoming == webview))
            .then_some(entity)
        });
        if (spares.contains(webview) && owner.is_none())
            || (owner.is_none() && workspace.tab(webview).is_none())
        {
            continue;
        }
        let Ok(page) = metadata.get(webview) else {
            continue;
        };
        if !IsGitPageUrl::from(page.url.as_str()).0 {
            continue;
        }
        let Some(path) = ParsedGitUrl::from(page.url.as_str())
            .path
            .or_else(|| workspace.directory(owner.unwrap_or(webview)))
        else {
            continue;
        };
        let context = PageContext {
            working_directory: path.to_string_lossy().to_string(),
            page_url: page.url.clone(),
        };
        commands.trigger(UiStateWrite::<RepositoryUiState>::from_event(
            webview, &context,
        ));
    }
}
