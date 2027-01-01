use crate::host::editor::EditReadOnly;
use bevy_app::prelude::*;
use bevy_app::prelude::{App, Plugin};
use bevy_ecs::prelude::*;
use bevy_ecs::prelude::{Changed, Commands};
use vmux_cef::prelude::{Browsers, can_emit_to};
use vmux_contract::event::{OutlineEvent, OutlineRow};
use vmux_ecs::Dirty;
use vmux_ecs::page::PageReady;

use crate::host::editor::FileView;
use crate::host::file_lifecycle::EditorFileLoadedSet;
use crate::host::status::FileInitialMetaSent;
use vmux_markdown::Parser as MarkdownParser;

pub(super) struct OutlinePlugin;

impl Plugin for OutlinePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (clear_on_file_change, emit_markdown)
                .chain()
                .after(EditorFileLoadedSet),
        );
    }
}

pub(crate) struct OutlineRows(Vec<OutlineRow>);

impl From<&str> for OutlineRows {
    fn from(text: &str) -> Self {
        let document = vmux_markdown::Document::from((vmux_markdown::Parser::DOCUMENT, text));
        let mut rows = Vec::with_capacity(document.headings.len());
        for heading in document.headings {
            rows.push(OutlineRow {
                name: heading.text,
                kind: 15,
                line: heading.line,
                end_line: heading.end_line,
                depth: heading.level.saturating_sub(1) as u16,
            });
        }
        Self(rows)
    }
}

impl From<&serde_json::Value> for OutlineRows {
    fn from(value: &serde_json::Value) -> Self {
        let mut rows = Vec::new();
        let Some(items) = value.as_array() else {
            return Self(rows);
        };
        let mut stack: Vec<(&serde_json::Value, u16)> =
            items.iter().rev().map(|item| (item, 0u16)).collect();
        while let Some((item, depth)) = stack.pop() {
            let name = item
                .get("name")
                .and_then(|value| value.as_str())
                .unwrap_or("")
                .to_string();
            if name.is_empty() {
                continue;
            }
            let kind = item
                .get("kind")
                .and_then(|value| value.as_u64())
                .unwrap_or(0) as u8;
            let line = [
                "/selectionRange/start/line",
                "/range/start/line",
                "/location/range/start/line",
            ]
            .into_iter()
            .find_map(|path| item.pointer(path).and_then(|value| value.as_u64()))
            .map(|value| value as u32)
            .unwrap_or(0);
            let end_line = ["/range/end/line", "/location/range/end/line"]
                .into_iter()
                .find_map(|path| item.pointer(path).and_then(|value| value.as_u64()))
                .map(|value| value as u32)
                .filter(|end_line| *end_line >= line)
                .unwrap_or(OutlineRow::OPEN_END);
            rows.push(OutlineRow {
                name,
                kind,
                line,
                end_line,
                depth,
            });
            if let Some(children) = item.get("children").and_then(|value| value.as_array()) {
                for child in children.iter().rev() {
                    stack.push((child, depth + 1));
                }
            }
        }
        Self(rows)
    }
}

impl From<OutlineRows> for Vec<OutlineRow> {
    fn from(rows: OutlineRows) -> Self {
        rows.0
    }
}

fn emit_markdown(
    query: Populated<
        (Entity, EditReadOnly, &FileView),
        (
            With<Dirty<OutlineRows>>,
            With<PageReady>,
            With<FileInitialMetaSent>,
        ),
    >,
    browsers: Option<NonSend<Browsers>>,
    mut commands: Commands,
) {
    for (entity, edit, file) in &query {
        if MarkdownParser::try_from(&file.path).is_err() {
            commands.entity(entity).remove::<Dirty<OutlineRows>>();
            continue;
        }
        if !browsers
            .as_deref()
            .is_some_and(|browsers| can_emit_to(browsers, &entity))
        {
            continue;
        }
        let items = Vec::from(OutlineRows::from(
            edit.core.buffer.rope.to_string().as_str(),
        ));
        commands.trigger(vmux_contract::FileUiStateWrite::from_event(
            entity,
            &OutlineEvent { items },
        ));
        commands.entity(entity).remove::<Dirty<OutlineRows>>();
    }
}

fn clear_on_file_change(
    query: Populated<Entity, (With<FileView>, Changed<FileView>)>,
    If(browsers): If<NonSend<Browsers>>,
    mut commands: Commands,
) {
    for entity in &query {
        if can_emit_to(&browsers, &entity) {
            commands.trigger(vmux_contract::FileUiStateWrite::from_event(
                entity,
                &OutlineEvent { items: Vec::new() },
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use std::mem;
    use std::path::PathBuf;

    use super::*;
    use crate::edit::highlight_cache::HighlightCache;
    use crate::host::editor::EditorBundle;
    use vmux_api::UiState;
    use vmux_api::editor::EditMode;
    use vmux_cef::prelude::Browsers;
    use vmux_contract::event::{FileDocumentKind, FileMetaEvent, FileUiState};

    #[derive(Resource, Default)]
    struct Published(FileUiState);

    impl Published {
        fn capture(event: On<vmux_contract::FileUiStateWrite>, mut state: ResMut<Self>) {
            let previous = mem::take(&mut state.0);
            state.0 = FileUiState::from_updates(Some(previous), vec![event.event().update.clone()]);
        }
    }

    struct OutlinePage {
        app: App,
        page: Entity,
    }

    impl OutlinePage {
        fn new() -> Self {
            let mut app = App::new();
            app.add_plugins((
                (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
                OutlinePlugin,
            ))
            .init_non_send::<Browsers>()
            .init_resource::<Published>()
            .add_observer(Published::capture);
            let path = PathBuf::from("/repo/one.md");
            let editor = Self::editor(path.clone(), "# One\nbody\n## Child\ntext\n");
            let page = app
                .world_mut()
                .spawn((
                    FileView { path },
                    editor,
                    Dirty::<OutlineRows>::default(),
                    PageReady {},
                ))
                .id();
            app.world_mut()
                .non_send_mut::<Browsers>()
                .set_externally_hosted(page);
            Self { app, page }
        }

        fn editor(path: PathBuf, text: &str) -> EditorBundle {
            let core = crate::edit::Document::from((
                path.clone(),
                "Markdown".to_string(),
                text,
                EditMode::Normal,
            ));
            EditorBundle::from((
                core,
                HighlightCache::from((path.as_path(), true, true)),
                Default::default(),
            ))
        }

        fn metadata(&mut self, revision: u64) {
            let path = self
                .app
                .world()
                .get::<FileView>(self.page)
                .unwrap()
                .path
                .to_string_lossy()
                .into_owned();
            self.app
                .world_mut()
                .trigger(vmux_contract::FileUiStateWrite::from_event(
                    self.page,
                    &FileMetaEvent {
                        revision,
                        path: path.clone(),
                        abs_path: path,
                        kind: FileDocumentKind::Markdown,
                        language: "Markdown".to_string(),
                        total_lines: 4,
                        indent: Default::default(),
                        line_ending: Default::default(),
                        encoding: Default::default(),
                    },
                ));
            self.app
                .world_mut()
                .entity_mut(self.page)
                .insert(FileInitialMetaSent);
        }

        fn names(&self) -> Vec<String> {
            let mut names = Vec::new();
            if let Some(outline) = &self.app.world().resource::<Published>().0.explorer.outline {
                for item in &outline.items {
                    names.push(item.name.clone());
                }
            }
            names
        }
    }

    #[test]
    fn markdown_outline_survives_document_metadata_arriving_after_page_readiness() {
        let mut fixture = OutlinePage::new();
        fixture.app.update();
        fixture.metadata(1);
        fixture.app.update();
        assert_eq!(fixture.names(), ["One", "Child"]);
    }

    #[test]
    fn markdown_outline_survives_file_change_and_metadata_in_the_same_frame() {
        let mut fixture = OutlinePage::new();
        fixture.metadata(1);
        fixture.app.update();
        assert_eq!(fixture.names(), ["One", "Child"]);
        let path = PathBuf::from("/repo/two.md");
        let editor = OutlinePage::editor(path.clone(), "# Two\nbody\n");
        fixture.app.world_mut().entity_mut(fixture.page).insert((
            FileView { path },
            editor,
            Dirty::<OutlineRows>::default(),
        ));
        fixture.metadata(2);
        fixture.app.update();
        assert_eq!(fixture.names(), ["Two"]);
    }

    #[test]
    fn markdown_outline_tracks_heading_ranges() {
        let markdown = "# One\na\n## Sub\nb\n## Sub2\nc\n# Two\nd\n";
        let rows = Vec::from(OutlineRows::from(markdown));
        let actual = rows
            .into_iter()
            .map(|row| (row.name, row.line, row.end_line))
            .collect::<Vec<_>>();
        assert_eq!(
            actual,
            vec![
                ("One".to_string(), 0, 5),
                ("Sub".to_string(), 2, 3),
                ("Sub2".to_string(), 4, 5),
                ("Two".to_string(), 6, OutlineRow::OPEN_END),
            ]
        );
    }

    #[test]
    fn markdown_outline_ignores_fenced_headings() {
        let rows = Vec::from(OutlineRows::from("# Real\n```\n# Fake\n```\n## After\n"));
        let names = rows.into_iter().map(|row| row.name).collect::<Vec<_>>();
        assert_eq!(names, vec!["Real".to_string(), "After".to_string()]);
    }

    #[test]
    fn lsp_outline_flattens_symbol_children() {
        let value = serde_json::json!([
            {
                "name": "Foo",
                "kind": 5,
                "range": { "start": { "line": 2 }, "end": { "line": 9 } },
                "selectionRange": { "start": { "line": 2 } },
                "children": [
                    { "name": "bar", "kind": 6, "selectionRange": { "start": { "line": 4 } } }
                ]
            }
        ]);
        let rows = Vec::from(OutlineRows::from(&value));
        let actual = rows
            .iter()
            .map(|row| {
                (
                    row.name.as_str(),
                    row.kind,
                    row.line,
                    row.end_line,
                    row.depth,
                )
            })
            .collect::<Vec<_>>();
        assert_eq!(
            actual,
            vec![("Foo", 5, 2, 9, 0), ("bar", 6, 4, OutlineRow::OPEN_END, 1)]
        );
    }

    #[test]
    fn invalid_lsp_symbol_range_stays_open() {
        let value = serde_json::json!([
            {
                "name": "broken",
                "kind": 12,
                "range": { "start": { "line": 3 }, "end": { "line": 1 } },
                "selectionRange": { "start": { "line": 3 } }
            }
        ]);
        let rows = Vec::from(OutlineRows::from(&value));
        assert_eq!(rows[0].line, 3);
        assert_eq!(rows[0].end_line, OutlineRow::OPEN_END);
    }
}
