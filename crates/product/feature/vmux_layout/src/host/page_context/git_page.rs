use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_ecs::page::{PageActivated, PageReady};
use vmux_ecs::{PageMetadata, UiPageReady, UiState, UiStateWrite};
use vmux_git::GitUrl;
use vmux_git::state::{GitPageContext, GitUiState};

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

#[derive(SystemParam)]
struct GitPageContextWriter<'w, 's> {
    owners: Query<
        'w,
        's,
        (
            Entity,
            Option<&'static Current>,
            Option<&'static Transition>,
        ),
        With<Stack>,
    >,
    workspace: Context<'w, 's>,
    spares: Query<'w, 's, (), With<WarmPageSpare>>,
    pages: Query<'w, 's, &'static PageMetadata>,
    commands: Commands<'w, 's>,
}

impl GitPageContextWriter<'_, '_> {
    fn context(&self, webview: Entity, allow_spare: bool) -> Option<GitPageContext> {
        let owner = self
            .owners
            .iter()
            .find_map(|(entity, current, transition)| {
                (current.is_some_and(|current| current.surface == Some(webview))
                    || transition.is_some_and(|transition| transition.incoming == webview))
                .then_some(entity)
            });
        if !allow_spare && self.spares.contains(webview) && owner.is_none() {
            return None;
        }
        if owner.is_none() && self.workspace.tab(webview).is_none() {
            return None;
        }
        let Ok(page) = self.pages.get(webview) else {
            return None;
        };
        if !GitUrl(&page.url).is_page() {
            return None;
        }
        let path = GitUrl(&page.url)
            .parse()
            .or_else(|| self.workspace.directory(owner.unwrap_or(webview)))?;
        let path = path.to_string_lossy().to_string();
        Some(GitPageContext {
            working_directory: path,
            page_url: page.url.clone(),
        })
    }

    fn publish(&mut self, webview: Entity, allow_spare: bool) {
        let Some(context) = self.context(webview, allow_spare) else {
            return;
        };
        self.commands
            .trigger(UiStateWrite::<GitUiState>::from_event(webview, &context));
    }
}

fn bootstrap(
    pages: Populated<(Entity, Option<&UiState<GitUiState>>), (With<Browser>, With<PageReady>)>,
    mut writer: GitPageContextWriter,
) {
    for (page, state) in &pages {
        let Some(expected) = writer.context(page, false) else {
            continue;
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
        writer.publish(page, false);
    }
}

fn on_ready(trigger: On<UiPageReady>, mut writer: GitPageContextWriter) {
    writer.publish(trigger.event().page, false);
}

fn on_activated(trigger: On<PageActivated>, mut writer: GitPageContextWriter) {
    writer.publish(trigger.event().webview, true);
}

fn sync(
    pages: Populated<Entity, (With<Browser>, Changed<PageMetadata>)>,
    mut writer: GitPageContextWriter,
) {
    for webview in &pages {
        writer.publish(webview, false);
    }
}
