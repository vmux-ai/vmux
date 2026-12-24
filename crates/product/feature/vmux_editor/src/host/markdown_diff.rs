use std::hash::{Hash, Hasher};
use std::path::PathBuf;
use vmux_ecs::UiPageReady;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_api::knowledge::{
    MarkdownRevisionDiffState, MarkdownRevisionRow, MarkdownRevisionRowKind,
};
use vmux_ecs::page::PageReady;
use vmux_ui::i18n::translate;

use crate::host::editor::{EditReadOnly, Editor, FileView};
use crate::host::file_lifecycle::EditorFileLoadedSet;
use crate::host::markdown::ParsedNote;

const MAX_LCS_LINES: usize = 600;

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

struct RevisionMidDiff<'a> {
    old: &'a [&'a str],
    new: &'a [&'a str],
    base: usize,
}

impl RevisionMidDiff<'_> {
    fn build(&self) -> (Vec<MarkdownRevisionRow>, u32, u32) {
        let (old, new, base) = (self.old, self.new, self.base);
        let (m, n) = (old.len(), new.len());
        if m > MAX_LCS_LINES || n > MAX_LCS_LINES {
            let mut rows = Vec::with_capacity(m.max(n));
            for i in 0..m.max(n) {
                let (l, r) = (old.get(i).copied(), new.get(i).copied());
                let kind = match (l, r) {
                    (Some(_), Some(_)) => MarkdownRevisionRowKind::Modified,
                    (Some(_), None) => MarkdownRevisionRowKind::Removed,
                    (None, Some(_)) => MarkdownRevisionRowKind::Added,
                    (None, None) => continue,
                };
                rows.push(MarkdownRevisionRow {
                    kind,
                    left_line: l.map(|_| (base + i + 1) as u32),
                    left_text: l.unwrap_or_default().to_string(),
                    right_line: r.map(|_| (base + i + 1) as u32),
                    right_text: r.unwrap_or_default().to_string(),
                });
            }
            return (rows, n as u32, m as u32);
        }
        let width = n + 1;
        let mut dp = vec![0u32; (m + 1) * width];
        for i in (0..m).rev() {
            for j in (0..n).rev() {
                dp[i * width + j] = if old[i] == new[j] {
                    dp[(i + 1) * width + j + 1] + 1
                } else {
                    dp[(i + 1) * width + j].max(dp[i * width + j + 1])
                };
            }
        }
        let (mut ops, mut i, mut j) = (Vec::new(), 0usize, 0usize);
        while i < m || j < n {
            if i < m && j < n && old[i] == new[j] {
                ops.push((0u8, i, j));
                i += 1;
                j += 1;
            } else if i < m && (j == n || dp[(i + 1) * width + j] >= dp[i * width + j + 1]) {
                ops.push((1u8, i, j));
                i += 1;
            } else {
                ops.push((2u8, i, j));
                j += 1;
            }
        }
        let (mut rows, mut added, mut removed, mut idx) = (Vec::new(), 0u32, 0u32, 0usize);
        while idx < ops.len() {
            if ops[idx].0 == 0 {
                let (_, oi, nj) = ops[idx];
                rows.push(MarkdownRevisionRow {
                    kind: MarkdownRevisionRowKind::Context,
                    left_line: Some((base + oi + 1) as u32),
                    left_text: old[oi].to_string(),
                    right_line: Some((base + nj + 1) as u32),
                    right_text: new[nj].to_string(),
                });
                idx += 1;
                continue;
            }
            let (mut dels, mut adds) = (Vec::new(), Vec::new());
            while idx < ops.len() && ops[idx].0 != 0 {
                if ops[idx].0 == 1 {
                    dels.push(ops[idx].1);
                } else {
                    adds.push(ops[idx].2);
                }
                idx += 1;
            }
            removed += dels.len() as u32;
            added += adds.len() as u32;
            for k in 0..dels.len().max(adds.len()) {
                let (l, r) = (dels.get(k).copied(), adds.get(k).copied());
                let kind = match (l, r) {
                    (Some(_), Some(_)) => MarkdownRevisionRowKind::Modified,
                    (Some(_), None) => MarkdownRevisionRowKind::Removed,
                    (None, Some(_)) => MarkdownRevisionRowKind::Added,
                    (None, None) => continue,
                };
                rows.push(MarkdownRevisionRow {
                    kind,
                    left_line: l.map(|oi| (base + oi + 1) as u32),
                    left_text: l.map(|oi| old[oi]).unwrap_or_default().to_string(),
                    right_line: r.map(|nj| (base + nj + 1) as u32),
                    right_text: r.map(|nj| new[nj]).unwrap_or_default().to_string(),
                });
            }
        }
        (rows, added, removed)
    }
}

fn sync_baseline(
    mut files: Query<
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
        if !ParsedNote::supports(&file.path) {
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

type ReadyDiffFiles<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static FileView,
        EditReadOnly,
        &'static mut MarkdownRevisionBaseline,
    ),
    (With<Editor>, With<PageReady>),
>;

fn publish_diff(
    mut files: ReadyDiffFiles,
    browsers: crate::host::delivery::Surface,
    mut commands: Commands,
) {
    if !browsers.available() {
        return;
    }
    for (entity, file, edit, mut baseline) in &mut files {
        if !ParsedNote::supports(&file.path) || !browsers.can_emit_to(&entity) {
            continue;
        }
        let current = edit.core.buffer.rope.to_string();
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        baseline.content.hash(&mut hasher);
        current.hash(&mut hasher);
        let hash = hasher.finish();
        if baseline.published && baseline.last_hash == hash {
            continue;
        }
        baseline.last_hash = hash;
        baseline.published = true;
        let old_lines: Vec<&str> = baseline.content.lines().collect();
        let new_lines: Vec<&str> = current.lines().collect();
        let mut prefix = 0usize;
        while prefix < old_lines.len()
            && prefix < new_lines.len()
            && old_lines[prefix] == new_lines[prefix]
        {
            prefix += 1;
        }
        let mut suffix = 0usize;
        while suffix + prefix < old_lines.len()
            && suffix + prefix < new_lines.len()
            && old_lines[old_lines.len() - 1 - suffix] == new_lines[new_lines.len() - 1 - suffix]
        {
            suffix += 1;
        }
        let mut rows = Vec::new();
        for (idx, line) in old_lines[..prefix].iter().enumerate() {
            let no = (idx + 1) as u32;
            rows.push(MarkdownRevisionRow {
                kind: MarkdownRevisionRowKind::Context,
                left_line: Some(no),
                left_text: (*line).to_string(),
                right_line: Some(no),
                right_text: (*line).to_string(),
            });
        }
        let (mid_rows, added, removed) = RevisionMidDiff {
            old: &old_lines[prefix..old_lines.len() - suffix],
            new: &new_lines[prefix..new_lines.len() - suffix],
            base: prefix,
        }
        .build();
        rows.extend(mid_rows);
        for offset in 0..suffix {
            let oi = old_lines.len() - suffix + offset;
            let nj = new_lines.len() - suffix + offset;
            rows.push(MarkdownRevisionRow {
                kind: MarkdownRevisionRowKind::Context,
                left_line: Some((oi + 1) as u32),
                left_text: old_lines[oi].to_string(),
                right_line: Some((nj + 1) as u32),
                right_text: new_lines[nj].to_string(),
            });
        }
        let state = MarkdownRevisionDiffState {
            path: file.path.to_string_lossy().into_owned(),
            baseline_label: baseline.label.clone(),
            current_label: translate("editor-revision-current"),
            has_changes: added > 0 || removed > 0,
            added,
            removed,
            rows,
        };
        commands.trigger(vmux_ecs::FileUiStateWrite::from_event(entity, &state));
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
        let (rows, added, removed) = RevisionMidDiff {
            old: &old,
            new: &new,
            base: 2,
        }
        .build();
        assert_eq!(removed, 2);
        assert_eq!(added, 3);
        assert!(rows.iter().any(|row| {
            row.kind == MarkdownRevisionRowKind::Modified
                && row.left_text == "status: Applied"
                && row.right_text == "status: Interview"
        }));
        assert!(rows.iter().any(|row| {
            row.kind == MarkdownRevisionRowKind::Added
                && row.left_line.is_none()
                && row.right_text == "- Prepare questions"
        }));
    }

    #[test]
    fn identical_revisions_report_no_changes() {
        let lines = ["# Notes", "All caught up."];
        let (rows, added, removed) = RevisionMidDiff {
            old: &lines,
            new: &lines,
            base: 0,
        }
        .build();
        assert_eq!(added, 0);
        assert_eq!(removed, 0);
        assert_eq!(rows.len(), 2);
        assert!(
            rows.iter()
                .all(|row| row.kind == MarkdownRevisionRowKind::Context)
        );
    }
}
