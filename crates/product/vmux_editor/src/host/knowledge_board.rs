use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use vmux_cef::prelude::{Browsers, can_emit_to};
use vmux_ecs::{UiEvent, UiIpcEventPlugin, UiPageReady};

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_api::knowledge::{
    KnowledgeBoardToggleRequest, KnowledgeKanbanCard, KnowledgeKanbanColumn,
    KnowledgeKanbanMoveRequest, KnowledgeKanbanState,
};
use vmux_contract::event::FileDirEntry;
use vmux_ecs::page::PageReady;
use vmux_markdown::{FrontmatterEdit, FrontmatterEditor, FrontmatterMetadata, PropertyKind};

use crate::host::editor::FileView;
use crate::host::file_lifecycle::{EditorFileLoadedSet, FileDir};
use crate::platform::{BoundedRegularFile, WrittenFile};
use vmux_path::CanonicalPath;

const KNOWN_STAGES: [&str; 12] = [
    "backlog",
    "todo",
    "to do",
    "applied",
    "screening",
    "interview",
    "in progress",
    "in review",
    "review",
    "offer",
    "done",
    "archived",
];

pub(crate) struct KnowledgeBoardPlugin;

impl Plugin for KnowledgeBoardPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(UiIpcEventPlugin::<(
            KnowledgeKanbanMoveRequest,
            KnowledgeBoardToggleRequest,
        )>::default())
            .add_observer(toggle_board)
            .add_observer(move_card)
            .add_observer(reset_board_on_ready)
            .add_systems(Update, publish_board.after(EditorFileLoadedSet));
    }
}

fn reset_board_on_ready(trigger: On<UiPageReady>, mut modes: Query<&mut DirectoryBoardMode>) {
    if let Ok(mut mode) = modes.get_mut(trigger.event().page) {
        mode.dirty = true;
    }
}

#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct DirectoryBoardMode {
    pub(crate) enabled: bool,
    pub(crate) folder: PathBuf,
    pub(crate) dirty: bool,
}

struct KanbanBoard<'a> {
    folder: &'a Path,
    entries: &'a [FileDirEntry],
    board_mode: bool,
}

impl From<KanbanBoard<'_>> for KnowledgeKanbanState {
    fn from(board: KanbanBoard<'_>) -> Self {
        let mut grouped: BTreeMap<String, (String, Vec<KnowledgeKanbanCard>)> = BTreeMap::new();
        let mut tagged_count = 0usize;
        let mut md_count = 0usize;
        for entry in board.entries {
            if entry.is_dir {
                continue;
            }
            let lower = entry.name.to_ascii_lowercase();
            if !(lower.ends_with(".md") || lower.ends_with(".markdown")) {
                continue;
            }
            let Some(text) = BoundedRegularFile::try_from((&entry.path, 2 * 1024 * 1024))
                .ok()
                .and_then(|file| file.0)
                .and_then(|bytes| String::from_utf8(bytes).ok())
            else {
                continue;
            };
            md_count += 1;
            let meta = FrontmatterMetadata::from(text.as_str());
            let (mut status, mut subtitle, mut tags, mut updated) =
                (String::new(), String::new(), Vec::new(), String::new());
            for prop in &meta.properties {
                let first = || prop.values.first().map(|v| v.trim().to_string());
                match prop.key.to_ascii_lowercase().as_str() {
                    "status" | "stage" if status.is_empty() => status = first().unwrap_or_default(),
                    "company" | "role" | "summary" | "description" if subtitle.is_empty() => {
                        subtitle = first().unwrap_or_default();
                    }
                    "tags" => tags.extend(prop.values.iter().cloned()),
                    "updated" | "date" | "due" if updated.is_empty() => {
                        updated = first().unwrap_or_default();
                    }
                    _ => {}
                }
            }
            if !status.is_empty() {
                tagged_count += 1;
            }
            let display_status = if status.is_empty() {
                "Untriaged".to_string()
            } else {
                status
            };
            let title = if !meta.title.trim().is_empty() {
                meta.title.trim().to_string()
            } else {
                Path::new(&entry.name)
                    .file_stem()
                    .map(|stem| stem.to_string_lossy().into_owned())
                    .unwrap_or_else(|| entry.name.clone())
            };
            let key = display_status.to_ascii_lowercase();
            let group = grouped
                .entry(key)
                .or_insert_with(|| (display_status.clone(), Vec::new()));
            group.1.push(KnowledgeKanbanCard {
                path: entry.path.clone(),
                title,
                status: group.0.clone(),
                subtitle,
                tags,
                updated,
            });
        }
        let mut columns: Vec<(usize, String, Vec<KnowledgeKanbanCard>)> = grouped
            .into_iter()
            .map(|(key, (label, mut cards))| {
                cards.sort_by_key(|a| a.title.to_lowercase());
                let rank = if key == "untriaged" {
                    usize::MAX
                } else {
                    KNOWN_STAGES
                        .iter()
                        .position(|stage| *stage == key)
                        .unwrap_or(KNOWN_STAGES.len())
                };
                (rank, label, cards)
            })
            .collect();
        columns.sort_by(|a, b| {
            a.0.cmp(&b.0)
                .then_with(|| a.1.to_lowercase().cmp(&b.1.to_lowercase()))
        });
        let available = md_count > 0 && tagged_count > 0;
        Self {
            folder: board.folder.to_string_lossy().into_owned(),
            available,
            board_mode: available && board.board_mode,
            columns: columns
                .into_iter()
                .map(|(_, status, cards)| KnowledgeKanbanColumn { status, cards })
                .collect(),
        }
    }
}

fn toggle_board(
    trigger: On<UiEvent<KnowledgeBoardToggleRequest>>,
    views: Query<&FileView>,
    mut modes: Query<&mut DirectoryBoardMode>,
    mut commands: Commands,
) {
    let entity = trigger.event().page;
    let Ok(view) = views.get(entity) else {
        return;
    };
    let enabled = trigger.event().payload.board_mode;
    if let Ok(mut mode) = modes.get_mut(entity) {
        mode.enabled = enabled;
        mode.folder.clone_from(&view.path);
        mode.dirty = true;
    } else {
        commands.entity(entity).insert(DirectoryBoardMode {
            enabled,
            folder: view.path.clone(),
            dirty: true,
        });
    }
}

fn move_card(
    trigger: On<UiEvent<KnowledgeKanbanMoveRequest>>,
    views: Query<&FileView>,
    mut modes: Query<&mut DirectoryBoardMode>,
    mut commands: Commands,
) {
    let entity = trigger.event().page;
    let Ok(view) = views.get(entity) else {
        return;
    };
    let request = &trigger.event().payload;
    let next_status = request.status.trim();
    if next_status.is_empty() {
        return;
    }
    let Ok(CanonicalPath(canonical_folder)) = CanonicalPath::try_from(view.path.as_path()) else {
        return;
    };
    let Ok(CanonicalPath(canonical_target)) = CanonicalPath::try_from(Path::new(&request.path))
    else {
        return;
    };
    if !canonical_target.starts_with(&canonical_folder) || !canonical_target.is_file() {
        return;
    }
    let is_markdown = canonical_target
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("md") || ext.eq_ignore_ascii_case("markdown"));
    if !is_markdown {
        return;
    }
    let Some(source) = BoundedRegularFile::try_from((&canonical_target, 2 * 1024 * 1024))
        .ok()
        .and_then(|file| file.0)
        .and_then(|bytes| String::from_utf8(bytes).ok())
    else {
        return;
    };
    let status_key = FrontmatterMetadata::from(source.as_str())
        .properties
        .into_iter()
        .find(|prop| {
            prop.key.eq_ignore_ascii_case("status") || prop.key.eq_ignore_ascii_case("stage")
        })
        .map(|prop| prop.key)
        .unwrap_or_else(|| "status".to_string());
    let values = vec![next_status.to_string()];
    let edit = FrontmatterEdit {
        original_key: &status_key,
        key: &status_key,
        kind: PropertyKind::Text,
        values: &values,
        remove: false,
    };
    let Ok(updated) = String::try_from(FrontmatterEditor(source.as_str(), &edit)) else {
        return;
    };
    if WrittenFile::try_from((&canonical_target, updated)).is_err() {
        return;
    }
    if let Ok(mut mode) = modes.get_mut(entity) {
        mode.dirty = true;
    } else {
        commands.entity(entity).insert(DirectoryBoardMode {
            enabled: true,
            folder: view.path.clone(),
            dirty: true,
        });
    }
}

fn publish_board(
    mut directories: Populated<
        (
            Entity,
            &FileView,
            Ref<'static, FileDir>,
            Option<&mut DirectoryBoardMode>,
        ),
        With<PageReady>,
    >,
    If(browsers): If<NonSend<Browsers>>,
    mut commands: Commands,
) {
    for (entity, file, directory, mode) in &mut directories {
        if !can_emit_to(&browsers, &entity) {
            continue;
        }
        let dirty = mode
            .as_ref()
            .is_some_and(|mode| mode.dirty || mode.folder != file.path);
        if !directory.is_changed() && !dirty && mode.is_some() {
            continue;
        }
        let enabled = mode.as_ref().is_some_and(|mode| mode.enabled);
        let state = KnowledgeKanbanState::from(KanbanBoard {
            folder: &file.path,
            entries: &directory.entries,
            board_mode: enabled,
        });
        commands.trigger(vmux_contract::FileUiStateWrite::from_event(entity, &state));
        if let Some(mut mode) = mode {
            mode.folder.clone_from(&file.path);
            mode.dirty = false;
        } else {
            commands.entity(entity).insert(DirectoryBoardMode {
                enabled: false,
                folder: file.path.clone(),
                dirty: false,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::directory::DirectoryPath;
    use std::fs;

    #[test]
    fn builds_status_columns_in_workflow_order() {
        let dir = vmux_test::TempDir::new("vmux-ed-src-host-knowledge-board").unwrap();
        let a = dir.path().join("acme.md");
        let b = dir.path().join("globex.md");
        let c = dir.path().join("initech.md");
        fs::write(
            &a,
            "---\ntitle: Acme Corp\nstatus: Offer\ncompany: Acme\ntags:\n  - rust\n---\n# Acme\n",
        )
        .unwrap();
        fs::write(
            &b,
            "---\ntitle: Globex\nstatus: Applied\ncompany: Globex\n---\n# Globex\n",
        )
        .unwrap();
        fs::write(
            &c,
            "---\ntitle: Initech\nstatus: Interview\nupdated: 2026-12-07\n---\n# Initech\n",
        )
        .unwrap();

        let entries = Vec::try_from(DirectoryPath(dir.path())).unwrap_or_default();
        let state = KnowledgeKanbanState::from(KanbanBoard {
            folder: dir.path(),
            entries: &entries,
            board_mode: true,
        });

        assert!(state.available);
        assert!(state.board_mode);
        let labels: Vec<&str> = state
            .columns
            .iter()
            .map(|col| col.status.as_str())
            .collect();
        assert_eq!(labels, vec!["Applied", "Interview", "Offer"]);
        assert_eq!(state.columns[0].cards[0].title, "Globex");
        assert_eq!(state.columns[1].cards[0].updated, "2026-12-07");
        assert_eq!(state.columns[2].cards[0].tags, vec!["rust"]);
    }

    #[test]
    fn move_card_rewrites_status_frontmatter_on_disk() {
        let dir = vmux_test::TempDir::new("vmux-ed-src-host-knowledge-board").unwrap();
        let note = dir.path().join("role.md");
        fs::write(
            &note,
            "---\ntitle: Staff Engineer\nstatus: Applied\n---\n\nPrep notes.\n",
        )
        .unwrap();
        let mut app = App::new();
        app.add_plugins((
            (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
            KnowledgeBoardPlugin,
        ));
        let entity = app
            .world_mut()
            .spawn(FileView {
                path: dir.path().to_path_buf(),
            })
            .id();

        app.world_mut().trigger(UiEvent {
            page: entity,
            payload: KnowledgeKanbanMoveRequest {
                path: note.to_string_lossy().into_owned(),
                status: "Interview".into(),
            },
        });
        app.update();

        let updated = fs::read_to_string(&note).unwrap();
        assert!(updated.contains("status: \"Interview\""));
        assert!(updated.contains("Prep notes."));
        assert!(
            app.world()
                .get::<DirectoryBoardMode>(entity)
                .is_some_and(|mode| mode.dirty)
        );
    }

    #[test]
    fn move_card_rejects_path_traversal_outside_folder() {
        let root = vmux_test::TempDir::new("vmux-ed-src-host-knowledge-board").unwrap();
        let board_dir = root.path().join("board");
        fs::create_dir_all(&board_dir).unwrap();
        let outside = root.path().join("outside.md");
        fs::write(&outside, "---\nstatus: Keep\n---\nSecret\n").unwrap();
        let traversal = board_dir.join("..").join("outside.md");
        let mut app = App::new();
        app.add_plugins((
            (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
            KnowledgeBoardPlugin,
        ));
        let entity = app
            .world_mut()
            .spawn(FileView {
                path: board_dir.clone(),
            })
            .id();

        app.world_mut().trigger(UiEvent {
            page: entity,
            payload: KnowledgeKanbanMoveRequest {
                path: traversal.to_string_lossy().into_owned(),
                status: "Hacked".into(),
            },
        });
        app.update();

        assert_eq!(
            fs::read_to_string(&outside).unwrap(),
            "---\nstatus: Keep\n---\nSecret\n"
        );
    }

    #[test]
    fn move_card_preserves_stage_frontmatter_key() {
        let dir = vmux_test::TempDir::new("vmux-ed-src-host-knowledge-board").unwrap();
        let note = dir.path().join("pipeline.md");
        fs::write(&note, "---\ntitle: Deal\nstage: Applied\n---\n\nBody.\n").unwrap();
        let mut app = App::new();
        app.add_plugins((
            (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
            KnowledgeBoardPlugin,
        ));
        let entity = app
            .world_mut()
            .spawn(FileView {
                path: dir.path().to_path_buf(),
            })
            .id();

        app.world_mut().trigger(UiEvent {
            page: entity,
            payload: KnowledgeKanbanMoveRequest {
                path: note.to_string_lossy().into_owned(),
                status: "Interview".into(),
            },
        });
        app.update();

        let updated = fs::read_to_string(&note).unwrap();
        assert!(updated.contains("stage: \"Interview\""));
        assert!(!updated.contains("status:"));
    }

    #[test]
    fn page_ready_marks_board_mode_dirty() {
        let mut app = App::new();
        app.add_plugins((
            (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
            KnowledgeBoardPlugin,
        ));
        let entity = app
            .world_mut()
            .spawn(DirectoryBoardMode {
                enabled: true,
                folder: PathBuf::from("/tmp"),
                dirty: false,
            })
            .id();
        app.world_mut().trigger(UiPageReady { page: entity });
        app.update();
        assert!(
            app.world()
                .get::<DirectoryBoardMode>(entity)
                .is_some_and(|mode| mode.dirty)
        );
    }
}
