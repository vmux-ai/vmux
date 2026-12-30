use std::collections::{HashMap, HashSet};
use vmux_contract::event::{ExplorerGoto, ExplorerReveal};
use vmux_ui::focus::FocusClaim;
use vmux_ui::hooks::send;
use vmux_ui::platform::Platform;

use dioxus::prelude::*;
use vmux_contract::event::{OutlineRow, TreeRow};
use vmux_ui::transport::HostEffect;

use super::MotionRow;
use crate::ui::note::NoteBlockIndex;
use crate::ui::outline_navigation::OutlineNavigation;

#[derive(Clone, Copy, PartialEq)]
pub(super) struct TreeRows {
    pub(super) rows: Signal<Vec<MotionRow>>,
    pub(super) generation: Signal<u32>,
}

impl TreeRows {
    pub(super) const MOTION_MS: u32 = 170;
}

pub(super) struct TreeRowsReconcile(pub(super) TreeRows, pub(super) Vec<TreeRow>);

impl From<TreeRowsReconcile> for () {
    fn from(TreeRowsReconcile(tree, next): TreeRowsReconcile) -> Self {
        let mut rows = tree.rows;
        let mut generation = tree.generation;
        let id = generation().wrapping_add(1);
        generation.set(id);
        let next_paths: HashSet<String> = next.iter().map(|row| row.path.clone()).collect();
        let current = rows
            .read()
            .iter()
            .filter(|motion| motion.visible)
            .map(|motion| motion.row.clone())
            .collect::<Vec<_>>();
        if current.is_empty() {
            rows.set(
                next.into_iter()
                    .map(|row| MotionRow { row, visible: true })
                    .collect(),
            );
            return;
        }
        let merged = MergedTreeRows::from((current.as_slice(), next.as_slice()))
            .0
            .into_iter()
            .map(|(row, visible)| MotionRow { row, visible })
            .collect();
        rows.set(merged);
        spawn(async move {
            Platform::sleep(0).await;
            if generation() != id {
                return;
            }
            let mut opening = rows.read().clone();
            for item in &mut opening {
                if next_paths.contains(&item.row.path) {
                    item.visible = true;
                }
            }
            rows.set(opening);

            Platform::sleep(TreeRows::MOTION_MS).await;
            if generation() != id {
                return;
            }
            rows.set(
                next.into_iter()
                    .map(|row| MotionRow { row, visible: true })
                    .collect(),
            );
        });
    }
}

pub(super) struct MergedTreeRows(pub(super) Vec<(TreeRow, bool)>);

impl From<(&[TreeRow], &[TreeRow])> for MergedTreeRows {
    fn from((current, next): (&[TreeRow], &[TreeRow])) -> Self {
        let current_paths: HashSet<&str> = current.iter().map(|row| row.path.as_str()).collect();
        let next_indices: HashMap<&str, usize> = next
            .iter()
            .enumerate()
            .map(|(index, row)| (row.path.as_str(), index))
            .collect();
        let mut exiting_after = vec![Vec::new(); next.len() + 1];
        let mut anchor = 0usize;
        for row in current {
            if let Some(index) = next_indices.get(row.path.as_str()) {
                anchor = index + 1;
            } else {
                exiting_after[anchor].push(row.clone());
            }
        }
        let exiting_count = exiting_after.iter().map(Vec::len).sum::<usize>();
        let mut merged = Vec::with_capacity(next.len() + exiting_count);
        merged.extend(exiting_after[0].drain(..).map(|row| (row, false)));
        for (index, row) in next.iter().cloned().enumerate() {
            let visible = current_paths.contains(row.path.as_str());
            merged.push((row, visible));
            merged.extend(exiting_after[index + 1].drain(..).map(|row| (row, false)));
        }
        Self(merged)
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(super) struct StickySection {
    pub(super) top: Signal<usize>,
}

impl StickySection {
    pub(super) const DEPTH_MAX: usize = 5;

    pub(super) fn set_top(mut self, index: usize) {
        if *self.top.peek() != index {
            self.top.set(index);
        }
    }

    pub(super) fn ancestor_chain(depths: &[u16], top: usize) -> Vec<usize> {
        let Some(&start) = depths.get(top) else {
            return Vec::new();
        };
        let mut lowest = start;
        let mut chain = Vec::new();
        for index in (0..top).rev() {
            let depth = depths[index];
            if depth >= lowest {
                continue;
            }
            lowest = depth;
            chain.push(index);
            if depth == 0 {
                break;
            }
        }
        chain.reverse();
        chain.truncate(Self::DEPTH_MAX);
        chain
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(super) struct TreeFocus {
    pub(super) key: Signal<String>,
}

impl TreeFocus {
    pub(super) fn row_id(path: &str) -> String {
        let hash = path
            .as_bytes()
            .iter()
            .fold(0xcbf29ce484222325u64, |hash, byte| {
                (hash ^ u64::from(*byte)).wrapping_mul(0x100000001b3)
            });
        format!("explorer-row-{hash:016x}")
    }

    pub(super) fn outline_key(row: &OutlineRow) -> String {
        format!("{}-{}", row.line, row.name)
    }

    pub(super) fn caret_symbol(rows: &[OutlineRow], line: u32) -> String {
        let mut innermost = String::new();
        for row in rows {
            if row.line <= line && line <= row.end_line {
                innermost = Self::outline_key(row);
            }
        }
        innermost
    }

    pub(super) fn goto_line(line: u32) {
        if let Some(mut navigation) = try_consume_context::<OutlineNavigation>() {
            let target = if !(navigation.note)() {
                Some(format!("file-line-{line}"))
            } else {
                NoteBlockIndex::from((navigation.blocks.read().as_slice(), line))
                    .0
                    .map(|index| format!("note-block-{index}"))
            };
            let Some(target) = target else {
                return;
            };
            navigation.line.set(Some(line));
            navigation
                .sections
                .select(target, format!("L{}", line.saturating_add(1)));
            if !(navigation.note)() {
                let _ = send(&ExplorerGoto {
                    path: String::new(),
                    line,
                });
            }
            return;
        }
        let _ = send(&ExplorerGoto {
            path: String::new(),
            line,
        });
    }

    pub(super) fn at(self, key: String) {
        let mut current = self.key;
        current.set(key);
    }

    pub(super) fn step(self, keys: &[String], forward: bool) {
        if keys.is_empty() {
            return;
        }
        let current = self.key.peek().clone();
        let at = keys.iter().position(|key| *key == current);
        let next = match (at, forward) {
            (Some(index), true) => (index + 1).min(keys.len() - 1),
            (Some(index), false) => index.saturating_sub(1),
            (None, true) => 0,
            (None, false) => keys.len() - 1,
        };
        let key = keys[next].clone();
        let id = Self::row_id(&key);
        self.at(key);
        let _ = bool::from(HostEffect::ScrollIntoView {
            element: id.clone(),
        });
        FocusClaim::new(id).request();
    }
}

pub(super) struct TreeFocusSchedule {
    pub(super) path: String,
    pub(super) generation: Signal<u32>,
    pub(super) reveal: ExplorerReveal,
}

impl From<TreeFocusSchedule> for () {
    fn from(mut schedule: TreeFocusSchedule) -> Self {
        let id = (schedule.generation)().wrapping_add(1);
        schedule.generation.set(id);
        let generation = schedule.generation;
        let path = schedule.path;
        let reveal = schedule.reveal;
        spawn(async move {
            Platform::sleep(TreeRows::MOTION_MS + 20).await;
            if generation() != id {
                return;
            }
            let row = TreeFocus::row_id(&path);
            let _ = bool::from(HostEffect::ScrollIntoView {
                element: row.clone(),
            });
            if reveal == ExplorerReveal::Requested {
                FocusClaim::new(row).request();
            }
        });
    }
}
