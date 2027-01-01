use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::PathBuf;
use vmux_cef::prelude::{Browsers, can_emit_to};

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_api::knowledge::{
    MarkdownRevisionDiffState, MarkdownRevisionRow, MarkdownRevisionRowKind,
};
use vmux_diff::{SideBySideDiff, SideBySideKind};
use vmux_ecs::UiPageReady;
use vmux_ecs::page::PageReady;
use vmux_i18n::translate;
use vmux_markdown::Parser as MarkdownParser;

use crate::host::editor::{EditReadOnly, Editor, FileView};
use crate::host::file_lifecycle::EditorFileLoadedSet;

pub(crate) struct MarkdownDiffPlugin;

impl Plugin for MarkdownDiffPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(reset_diff_on_ready).add_systems(
            Update,
            (sync_baseline, publish_diff)
                .chain()
                .after(EditorFileLoadedSet),
        );
    }
}

fn reset_diff_on_ready(
    trigger: On<UiPageReady>,
    mut baselines: Query<&mut MarkdownRevisionBaseline>,
) {
    if let Ok(mut baseline) = baselines.get_mut(trigger.event().page) {
        baseline.published = false;
    }
}

#[derive(Component, Clone, Debug, Default)]
pub(crate) struct MarkdownRevisionBaseline {
    pub(crate) path: PathBuf,
    pub(crate) content: String,
    pub(crate) label: String,
    pub(crate) last_hash: u64,
    pub(crate) published: bool,
}

fn sync_baseline(
    mut files: Populated<
        (
            Entity,
            &FileView,
            EditReadOnly,
            Option<&mut MarkdownRevisionBaseline>,
        ),
        With<Editor>,
    >,
    mut commands: Commands,
) {
    for (entity, file, edit, baseline) in &mut files {
        if MarkdownParser::try_from(&file.path).is_err() {
            if baseline.is_some() {
                commands.entity(entity).remove::<MarkdownRevisionBaseline>();
            }
            continue;
        }
        if baseline.as_ref().is_none_or(|b| b.path != file.path) {
            commands.entity(entity).insert(MarkdownRevisionBaseline {
                path: file.path.clone(),
                content: edit.core.buffer.rope.to_string(),
                label: translate("editor-revision-baseline"),
                last_hash: 0,
                published: false,
            });
        }
    }
}

fn publish_diff(
    mut files: Populated<
        (
            Entity,
            &FileView,
            EditReadOnly,
            &mut MarkdownRevisionBaseline,
        ),
        (With<Editor>, With<PageReady>),
    >,
    If(browsers): If<NonSend<Browsers>>,
    mut commands: Commands,
) {
    for (entity, file, edit, mut baseline) in &mut files {
        if MarkdownParser::try_from(&file.path).is_err() || !can_emit_to(&browsers, &entity) {
            continue;
        }
        let current = edit.core.buffer.rope.to_string();
        let mut hasher = DefaultHasher::new();
        baseline.content.hash(&mut hasher);
        current.hash(&mut hasher);
        let hash = hasher.finish();
        if baseline.published && baseline.last_hash == hash {
            continue;
        }
        baseline.last_hash = hash;
        baseline.published = true;
        let diff = SideBySideDiff::from((baseline.content.as_str(), current.as_str()));
        let mut rows = Vec::with_capacity(diff.rows.len());
        for row in diff.rows {
            let kind = match row.kind {
                SideBySideKind::Context => MarkdownRevisionRowKind::Context,
                SideBySideKind::Added => MarkdownRevisionRowKind::Added,
                SideBySideKind::Removed => MarkdownRevisionRowKind::Removed,
                SideBySideKind::Modified => MarkdownRevisionRowKind::Modified,
            };
            rows.push(MarkdownRevisionRow {
                kind,
                left_line: row.left_line,
                left_text: row.left_text,
                right_line: row.right_line,
                right_text: row.right_text,
            });
        }
        let state = MarkdownRevisionDiffState {
            path: file.path.to_string_lossy().into_owned(),
            baseline_label: baseline.label.clone(),
            current_label: translate("editor-revision-current"),
            has_changes: diff.stats.added > 0 || diff.stats.removed > 0,
            added: diff.stats.added,
            removed: diff.stats.removed,
            rows,
        };
        commands.trigger(vmux_contract::FileUiStateWrite::from_event(entity, &state));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aligns_modified_added_and_removed_markdown_lines_side_by_side() {
        let old = ["status: Applied", "- Study algorithms", "- Review notes"];
        let new = [
            "status: Interview",
            "- Study algorithms",
            "- Practice system design",
            "- Prepare questions",
        ];
        let diff = SideBySideDiff::from((old.as_slice(), new.as_slice(), 2));
        assert_eq!(diff.stats.removed, 2);
        assert_eq!(diff.stats.added, 3);
        assert!(diff.rows.iter().any(|row| {
            row.kind == SideBySideKind::Modified
                && row.left_text == "status: Applied"
                && row.right_text == "status: Interview"
        }));
        assert!(diff.rows.iter().any(|row| {
            row.kind == SideBySideKind::Added
                && row.left_line.is_none()
                && row.right_text == "- Prepare questions"
        }));
    }

    #[test]
    fn identical_revisions_report_no_changes() {
        let lines = ["# Notes", "All caught up."];
        let diff = SideBySideDiff::from((lines.as_slice(), lines.as_slice(), 0));
        assert_eq!(diff.stats.added, 0);
        assert_eq!(diff.stats.removed, 0);
        assert_eq!(diff.rows.len(), 2);
        assert!(
            diff.rows
                .iter()
                .all(|row| row.kind == SideBySideKind::Context)
        );
    }
}
