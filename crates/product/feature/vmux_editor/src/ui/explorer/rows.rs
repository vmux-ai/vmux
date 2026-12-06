use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use vmux_ecs::event::{ExplorerGoto, ExplorerReveal};
use vmux_ui::focus::FocusClaim;
use vmux_ui::hooks::send;
use vmux_ui::platform::Platform;

use dioxus::prelude::*;
use vmux_ecs::event::{OutlineRow, TreeRow};
use vmux_ui::scroll::ScrollIntoView;

use super::MotionRow;

#[derive(Clone, Copy, PartialEq)]
pub(super) struct TreeRows {
    pub(super) rows: Signal<Vec<MotionRow>>,
    pub(super) generation: Signal<u32>,
}

impl TreeRows {
    pub(super) const MOTION_MS: u32 = 170;

    pub(super) fn reconcile(self, next: Vec<TreeRow>) {
        let mut rows = self.rows;
        let generation = self.generation;
        let id = self.claim();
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
        let merged = Self::merge(&current, &next)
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

            Platform::sleep(Self::MOTION_MS).await;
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

    pub(super) fn claim(self) -> u32 {
        let mut generation = self.generation;
        let id = generation().wrapping_add(1);
        generation.set(id);
        id
    }

    pub(super) fn paths(self) -> Vec<String> {
        let mut paths = Vec::new();
        for motion in self.rows.peek().iter() {
            paths.push(motion.row.path.clone());
        }
        paths
    }

    pub(super) fn merge(current: &[TreeRow], next: &[TreeRow]) -> Vec<(TreeRow, bool)> {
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
        merged
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(super) struct StickySection {
    pub(super) scroller: Signal<Option<Rc<MountedData>>>,
    list: Signal<Option<Rc<MountedData>>>,
    pub(super) top: Signal<usize>,
    measuring: Signal<bool>,
    pending: Signal<bool>,
}

impl StickySection {
    const ROW_HEIGHT: f64 = 22.0;
    pub(super) const DEPTH_MAX: usize = 5;

    pub(super) fn new(scroller: Signal<Option<Rc<MountedData>>>) -> Self {
        Self {
            scroller,
            list: use_signal(|| None::<Rc<MountedData>>),
            top: use_signal(|| 0usize),
            measuring: use_signal(|| false),
            pending: use_signal(|| false),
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

    pub(super) fn mounted(self, element: Rc<MountedData>) {
        let mut list = self.list;
        list.set(Some(element));
        self.measure();
    }

    pub(super) fn measure(self) {
        let mut pending = self.pending;
        if *self.measuring.peek() {
            pending.set(true);
            return;
        }
        let scroller = self.scroller.peek().clone();
        let list = self.list.peek().clone();
        let (Some(scroller), Some(list)) = (scroller, list) else {
            return;
        };
        let mut measuring = self.measuring;
        let mut top = self.top;
        measuring.set(true);
        spawn(async move {
            let outer = scroller.get_client_rect().await;
            let inner = list.get_client_rect().await;
            measuring.set(false);
            if let (Ok(outer), Ok(inner)) = (outer, inner) {
                let hidden = outer.origin.y - inner.origin.y;
                let index = (hidden / Self::ROW_HEIGHT).floor().max(0.0) as usize;
                if *top.peek() != index {
                    top.set(index);
                }
            }
            if *pending.peek() {
                pending.set(false);
                self.measure();
            }
        });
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
            if row.contains(line) {
                innermost = Self::outline_key(row);
            }
        }
        innermost
    }

    pub(super) fn goto_line(line: u32) {
        if let Some(navigation) =
            try_consume_context::<crate::ui::outline_navigation::OutlineNavigation>()
        {
            navigation.select(line);
            return;
        }
        let _ = send(&ExplorerGoto {
            path: String::new(),
            line,
        });
    }

    pub(super) fn schedule(path: String, mut generation: Signal<u32>, reveal: ExplorerReveal) {
        let id = generation().wrapping_add(1);
        generation.set(id);
        spawn(async move {
            Platform::sleep(TreeRows::MOTION_MS + 20).await;
            if generation() != id {
                return;
            }
            let row = Self::row_id(&path);
            ScrollIntoView::nearest(&row);
            if reveal == ExplorerReveal::Requested {
                FocusClaim::new(row).request();
            }
        });
    }

    pub(super) fn cancel(mut generation: Signal<u32>) {
        let id = generation.peek().wrapping_add(1);
        generation.set(id);
    }

    pub(super) fn at(self, key: String) {
        let mut current = self.key;
        current.set(key);
    }

    pub(super) fn reveal(self, key: String) {
        let id = Self::row_id(&key);
        self.at(key);
        ScrollIntoView::nearest(&id);
        FocusClaim::new(id).request();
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
        self.reveal(keys[next].clone());
    }
}
