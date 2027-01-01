use bevy_app::prelude::*;
use bevy_app::prelude::{App, Plugin};
use bevy_ecs::prelude::*;
use bevy_ecs::prelude::{Commands, Entity, MessageWriter, Populated, PopulatedMessageReader, With};
use std::path::PathBuf;
use vmux_ecs::PageMetadata;
#[cfg(test)]
use vmux_ecs::UiEvent;
use vmux_ecs::page::{HostHistory, HostHistoryObserve, HostHistorySet, HostHistoryTraversed};
use vmux_path::FileUrl;

use crate::host::editor::{FileNavigateRequest, FileView};
use crate::host::viewport::FileViewport;

pub(crate) struct HistoryPlugin;

impl Plugin for HistoryPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                show_traversed_file_view.in_set(HostHistorySet::Apply),
                record_file_view_visit.in_set(HostHistorySet::Record),
            ),
        );
    }
}

fn show_traversed_file_view(
    mut traversed: PopulatedMessageReader<HostHistoryTraversed>,
    mut commands: Commands,
) {
    for event in traversed.read() {
        let Some(path) = FileUrl::try_from(&event.entry.url)
            .and_then(PathBuf::try_from)
            .ok()
        else {
            continue;
        };
        commands.trigger(FileNavigateRequest {
            entity: event.webview,
            path,
            top_line: event.entry.top_line,
            page_url: None,
        });
    }
}

fn record_file_view_visit(
    views: Populated<(Entity, &PageMetadata, &FileViewport, &HostHistory), With<FileView>>,
    mut observations: MessageWriter<HostHistoryObserve>,
) {
    for (entity, metadata, viewport, history) in &views {
        if metadata.url.is_empty()
            || history.entries.get(history.cursor).is_some_and(|entry| {
                entry.url == metadata.url && entry.top_line == viewport.top_row
            })
        {
            continue;
        }
        observations.write(HostHistoryObserve {
            webview: entity,
            url: metadata.url.clone(),
            top_line: viewport.top_row,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vmux_contract::event::FileOpenEvent;
    use vmux_contract::page_open::PageOpenTask;
    use vmux_ecs::page::{HostHistoryDelta, HostHistoryStep, PagePlugin};
    use vmux_ecs::{PageOpenId, PrimitivesPlugin};

    use crate::host::navigation::NavigationPlugin;
    use crate::host::page_open::PageOpenPlugin;

    struct Editor {
        app: App,
        view: Entity,
        dir: vmux_test::TempDir,
    }

    impl Editor {
        fn opened(name: &str) -> Self {
            let dir = vmux_test::TempDir::new("vmux-ed-src-host-history").unwrap();
            let mut app = App::new();
            app.add_plugins((bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin))
                .add_plugins(PagePlugin)
                .add_plugins(PrimitivesPlugin)
                .add_plugins(NavigationPlugin)
                .add_plugins(HistoryPlugin)
                .add_plugins(PageOpenPlugin);

            let navigation = PageOpenId::new();
            let stack = app
                .world_mut()
                .spawn(vmux_contract::PageNavigation(navigation))
                .id();
            app.world_mut().spawn(PageOpenTask {
                id: navigation,
                stack,
                url: format!("file://{}", dir.path().join(name).display()),
                request_id: None,
            });
            app.update();
            app.update();
            let view = app
                .world_mut()
                .query_filtered::<Entity, With<FileView>>()
                .single(app.world())
                .expect("opening a file:// page spawns one file view");
            Self { app, view, dir }
        }

        fn open(&mut self, name: &str) {
            let path = self.dir.path().join(name).to_string_lossy().into_owned();
            self.app.world_mut().trigger(UiEvent {
                page: self.view,
                payload: FileOpenEvent { path },
            });
            self.app.update();
        }

        fn scroll_to(&mut self, top_row: u32) {
            self.app
                .world_mut()
                .get_mut::<FileViewport>(self.view)
                .expect("a file view has a viewport")
                .top_row = top_row;
            self.app.update();
        }

        fn step(&mut self, delta: HostHistoryDelta) {
            self.app.world_mut().write_message(HostHistoryStep {
                webview: self.view,
                delta,
            });
            self.app.update();
        }

        fn showing(&self) -> String {
            self.app
                .world()
                .get::<FileView>(self.view)
                .expect("a file view")
                .path
                .file_name()
                .expect("a named file")
                .to_string_lossy()
                .into_owned()
        }

        fn top_row(&self) -> u32 {
            self.app
                .world()
                .get::<FileViewport>(self.view)
                .expect("a file view has a viewport")
                .top_row
        }

        fn history(&self) -> &HostHistory {
            self.app
                .world()
                .get::<HostHistory>(self.view)
                .expect("a file view owns its history")
        }
    }

    #[test]
    fn back_and_forward_walk_the_files_the_editor_opened() {
        let mut editor = Editor::opened("a.rs");
        editor.open("b.rs");
        editor.open("c.rs");
        assert!((editor.history().cursor > 0));
        assert!(!(editor.history().cursor + 1 < editor.history().entries.len()));

        editor.step(HostHistoryDelta::Back);
        assert_eq!(editor.showing(), "b.rs");
        assert!((editor.history().cursor + 1 < editor.history().entries.len()));

        editor.step(HostHistoryDelta::Back);
        assert_eq!(editor.showing(), "a.rs");
        assert!(!(editor.history().cursor > 0));

        editor.step(HostHistoryDelta::Forward);
        assert_eq!(editor.showing(), "b.rs");
    }

    #[test]
    fn opening_a_file_after_going_back_drops_the_forward_trail() {
        let mut editor = Editor::opened("a.rs");
        editor.open("b.rs");
        editor.open("c.rs");
        editor.step(HostHistoryDelta::Back);
        editor.step(HostHistoryDelta::Back);

        editor.open("d.rs");

        assert!(!(editor.history().cursor + 1 < editor.history().entries.len()));
        editor.step(HostHistoryDelta::Back);
        assert_eq!(editor.showing(), "a.rs");
        editor.step(HostHistoryDelta::Forward);
        assert_eq!(editor.showing(), "d.rs");
    }

    #[test]
    fn going_back_lands_on_the_line_the_file_was_left_at() {
        let mut editor = Editor::opened("a.rs");
        editor.scroll_to(120);
        editor.open("b.rs");
        assert_eq!(editor.top_row(), 0);

        editor.step(HostHistoryDelta::Back);

        assert_eq!(editor.showing(), "a.rs");
        assert_eq!(editor.top_row(), 120);
    }
}
