use std::collections::{HashMap, HashSet};

use dioxus_core::ElementId;

use crate::tui::elements::{NodeKind, NodeSpec};
use crate::tui::style::TuiStyle;
use crate::tui::theme::Palette;

#[derive(Clone, Debug)]
pub struct TuiDomNode {
    pub id: ElementId,
    pub spec: NodeSpec,
    pub parent: Option<ElementId>,
    pub children: Vec<ElementId>,
    pub listeners: HashSet<&'static str>,
    pub scroll_override: Option<(u16, u16)>,
    pub caret_override: Option<usize>,
    pub placeholder: bool,
}

impl From<ElementId> for TuiDomNode {
    fn from(id: ElementId) -> Self {
        Self {
            id,
            spec: NodeSpec {
                kind: NodeKind::Box,
                id: None,
                focusable: false,
                style: TuiStyle::default(),
            },
            parent: None,
            children: Vec::new(),
            listeners: HashSet::new(),
            scroll_override: None,
            caret_override: None,
            placeholder: false,
        }
    }
}

impl From<(ElementId, String)> for TuiDomNode {
    fn from((id, text): (ElementId, String)) -> Self {
        Self {
            id,
            spec: NodeSpec {
                kind: NodeKind::Text(text),
                id: None,
                focusable: false,
                style: TuiStyle::default(),
            },
            parent: None,
            children: Vec::new(),
            listeners: HashSet::new(),
            scroll_override: None,
            caret_override: None,
            placeholder: false,
        }
    }
}

pub struct TuiDomTree {
    pub(crate) nodes: HashMap<ElementId, TuiDomNode>,
    pub(super) stack: Vec<ElementId>,
    pub(super) next_anonymous: usize,
    pub(super) dirty: bool,
    pub(super) palette: Palette,
}

pub(crate) struct TuiDomTreeMut<'a>(pub(crate) &'a mut TuiDomTree);

impl Default for TuiDomTree {
    fn default() -> Self {
        Self::from(Palette::default())
    }
}

impl From<Palette> for TuiDomTree {
    fn from(palette: Palette) -> Self {
        let mut nodes = HashMap::new();
        nodes.insert(
            ElementId(0),
            TuiDomNode {
                id: ElementId(0),
                spec: NodeSpec {
                    kind: NodeKind::Box,
                    id: None,
                    focusable: false,
                    style: TuiStyle {
                        width: vmux_flex::Val::Percent(100.0),
                        height: vmux_flex::Val::Percent(100.0),
                        ..TuiStyle::default()
                    },
                },
                parent: None,
                children: Vec::new(),
                listeners: HashSet::new(),
                scroll_override: None,
                caret_override: None,
                placeholder: false,
            },
        );
        Self {
            nodes,
            stack: Vec::new(),
            next_anonymous: usize::MAX / 2,
            dirty: true,
            palette,
        }
    }
}

impl TuiDomTree {
    pub fn node(&self, id: ElementId) -> Option<&TuiDomNode> {
        self.nodes.get(&id)
    }

    pub fn all_nodes(&self) -> &HashMap<ElementId, TuiDomNode> {
        &self.nodes
    }

    pub fn is_dirty(&self) -> bool {
        self.dirty
    }

    pub fn has_animation(&self) -> bool {
        self.nodes
            .values()
            .any(|node| matches!(node.spec.kind, NodeKind::MatrixRain { .. }))
    }

    pub fn is_descendant(&self, candidate: ElementId, ancestor: ElementId) -> bool {
        let mut cursor = Some(candidate);
        while let Some(current) = cursor {
            if current == ancestor {
                return true;
            }
            cursor = self.nodes.get(&current).and_then(|n| n.parent);
        }
        false
    }
}

impl<'a> TuiDomTreeMut<'a> {
    pub fn clear_dirty(self) {
        self.0.dirty = false;
    }

    pub fn mark_dirty(self) {
        self.0.dirty = true;
    }
}
