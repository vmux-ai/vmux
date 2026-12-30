use std::mem;
use std::sync::Arc;

use serde::{Serialize, Serializer};

pub(super) const MAX_LEAF_BYTES: usize = 1024;
pub(super) const MIN_LEAF_BYTES: usize = 256;
pub(super) const MAX_CHILDREN: usize = 16;
pub(super) const MIN_CHILDREN: usize = 8;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Summary {
    pub(super) bytes: usize,
    pub(super) chars: usize,
    pub(super) utf16: usize,
    pub(super) breaks: usize,
}

#[derive(Clone, Debug)]
pub(super) struct Node(pub(super) Arc<NodeData>);

#[derive(Clone, Debug)]
pub(super) enum NodeData {
    Leaf {
        summary: Summary,
        text: String,
    },
    Branch {
        height: u8,
        summary: Summary,
        children: Vec<Node>,
    },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct NodeSummary(pub(super) Summary);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct NodeHeight(pub(super) u8);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct LeafSplitIdx(pub(super) usize);

pub(super) struct BuildLeaves;

pub(super) struct BuildTree;

pub(super) struct NodeCollectText;

pub(super) struct LeafNode;

pub(super) struct BranchNode;

pub(super) struct PairLeaves;

impl From<&str> for Summary {
    fn from(text: &str) -> Self {
        let bytes = text.as_bytes();
        let mut breaks = 0usize;
        let mut idx = 0usize;
        while idx < bytes.len() {
            match bytes[idx] {
                b'\n' => {
                    breaks += 1;
                    idx += 1;
                }
                b'\r' => {
                    breaks += 1;
                    if bytes.get(idx + 1) == Some(&b'\n') {
                        idx += 2;
                    } else {
                        idx += 1;
                    }
                }
                _ => idx += 1,
            }
        }
        let mut chars = 0usize;
        let mut utf16 = 0usize;
        for ch in text.chars() {
            chars += 1;
            utf16 += ch.len_utf16();
        }
        Self {
            bytes: text.len(),
            chars,
            utf16,
            breaks,
        }
    }
}

impl From<&[Node]> for Summary {
    fn from(children: &[Node]) -> Self {
        let mut total = Self::default();
        for child in children {
            let child_summary = NodeSummary::from(child).0;
            total.bytes += child_summary.bytes;
            total.chars += child_summary.chars;
            total.utf16 += child_summary.utf16;
            total.breaks += child_summary.breaks;
        }
        total
    }
}

impl From<&Node> for NodeSummary {
    fn from(node: &Node) -> Self {
        match node.0.as_ref() {
            NodeData::Leaf { summary, .. } | NodeData::Branch { summary, .. } => Self(*summary),
        }
    }
}

impl From<&Option<Node>> for NodeSummary {
    fn from(node: &Option<Node>) -> Self {
        match node {
            Some(inner) => Self::from(inner),
            None => Self(Summary::default()),
        }
    }
}

impl From<&Node> for NodeHeight {
    fn from(node: &Node) -> Self {
        match node.0.as_ref() {
            NodeData::Leaf { .. } => Self(0),
            NodeData::Branch { height, .. } => Self(*height),
        }
    }
}

impl From<(&Node, &mut String)> for NodeCollectText {
    fn from((node, out): (&Node, &mut String)) -> Self {
        match node.0.as_ref() {
            NodeData::Leaf { text, .. } => out.push_str(text),
            NodeData::Branch { children, .. } => {
                for child in children {
                    let _ = Self::from((child, &mut *out));
                }
            }
        }
        Self
    }
}

impl Serialize for Node {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut out = String::with_capacity(NodeSummary::from(self).0.bytes);
        let _ = NodeCollectText::from((self, &mut out));
        serializer.serialize_str(&out)
    }
}

impl From<(&str, usize)> for LeafSplitIdx {
    fn from((text, target): (&str, usize)) -> Self {
        let bytes = text.as_bytes();
        let mut mid = target.min(bytes.len().saturating_sub(1)).max(1);
        while mid > 0 && !text.is_char_boundary(mid) {
            mid -= 1;
        }
        if mid == 0 {
            mid = 1;
            while mid < bytes.len() && !text.is_char_boundary(mid) {
                mid += 1;
            }
        }
        if mid > 0 && mid < bytes.len() && bytes[mid - 1] == b'\r' && bytes[mid] == b'\n' {
            if mid + 1 < bytes.len() {
                mid += 1;
            } else if mid > 1 {
                mid -= 1;
            }
        }
        Self(mid)
    }
}

impl From<(String, &mut Option<Node>)> for LeafNode {
    fn from((text, out): (String, &mut Option<Node>)) -> Self {
        if text.is_empty() {
            *out = None;
            return Self;
        }
        let summary = Summary::from(text.as_str());
        *out = Some(Node(Arc::new(NodeData::Leaf { summary, text })));
        Self
    }
}

impl From<(u8, Vec<Node>, &mut Option<Node>)> for BranchNode {
    fn from((height, mut children, out): (u8, Vec<Node>, &mut Option<Node>)) -> Self {
        if children.is_empty() {
            *out = None;
        } else if children.len() == 1 {
            *out = children.pop();
        } else {
            let summary = Summary::from(children.as_slice());
            *out = Some(Node(Arc::new(NodeData::Branch {
                height,
                summary,
                children,
            })));
        }
        Self
    }
}

impl From<(&str, &mut Vec<Node>)> for BuildLeaves {
    fn from((mut rest, leaves): (&str, &mut Vec<Node>)) -> Self {
        while !rest.is_empty() {
            if rest.len() <= MAX_LEAF_BYTES {
                let mut node = None;
                let _ = LeafNode::from((rest.to_owned(), &mut node));
                if let Some(leaf) = node {
                    leaves.push(leaf);
                }
                break;
            }
            let target = if rest.len() <= MAX_LEAF_BYTES + MIN_LEAF_BYTES {
                rest.len() / 2
            } else {
                MAX_LEAF_BYTES - 1
            };
            let cut = LeafSplitIdx::from((rest, target)).0;
            let (head, tail) = rest.split_at(cut);
            let mut node = None;
            let _ = LeafNode::from((head.to_owned(), &mut node));
            if let Some(leaf) = node {
                leaves.push(leaf);
            }
            rest = tail;
        }
        Self
    }
}

impl From<(&mut Vec<Node>, &mut Option<Node>)> for BuildTree {
    fn from((nodes, out): (&mut Vec<Node>, &mut Option<Node>)) -> Self {
        if nodes.is_empty() {
            *out = None;
            return Self;
        }
        let mut level = mem::take(nodes);
        let mut height = 1u8;
        while level.len() > 1 {
            let mut next = Vec::with_capacity(level.len().div_ceil(MAX_CHILDREN));
            let mut iter = level.into_iter();
            let mut groups: Vec<Vec<Node>> = Vec::new();
            loop {
                let group: Vec<Node> = iter.by_ref().take(MAX_CHILDREN).collect();
                if group.is_empty() {
                    break;
                }
                groups.push(group);
            }
            if groups.len() >= 2
                && let Some(last_len) = groups.last().map(Vec::len)
                && last_len < MIN_CHILDREN
                && let Some(mut last) = groups.pop()
                && let Some(mut prev) = groups.pop()
            {
                let total = prev.len() + last.len();
                let split = total / 2;
                let mut combined = Vec::with_capacity(total);
                combined.append(&mut prev);
                combined.append(&mut last);
                let right = combined.split_off(split);
                groups.push(combined);
                groups.push(right);
            }
            for children in groups {
                let mut branch = None;
                let _ = BranchNode::from((height, children, &mut branch));
                if let Some(node) = branch {
                    next.push(node);
                }
            }
            level = next;
            height = height.saturating_add(1);
        }
        *out = level.pop();
        Self
    }
}

impl From<(&str, &str, &mut Option<Node>, &mut Option<Node>)> for PairLeaves {
    fn from(
        (left, right, first, second): (&str, &str, &mut Option<Node>, &mut Option<Node>),
    ) -> Self {
        let total = left.len() + right.len();
        if total <= MAX_LEAF_BYTES {
            let mut combined = String::with_capacity(total);
            combined.push_str(left);
            combined.push_str(right);
            let _ = LeafNode::from((combined, first));
            *second = None;
            return Self;
        }
        if left.len() >= MIN_LEAF_BYTES
            && right.len() >= MIN_LEAF_BYTES
            && left.len() <= MAX_LEAF_BYTES
            && right.len() <= MAX_LEAF_BYTES
        {
            let _ = LeafNode::from((left.to_owned(), first));
            let _ = LeafNode::from((right.to_owned(), second));
            return Self;
        }
        let mut combined = String::with_capacity(total);
        combined.push_str(left);
        combined.push_str(right);
        let cut = LeafSplitIdx::from((combined.as_str(), total / 2)).0;
        let (a, b) = combined.split_at(cut);
        let _ = LeafNode::from((a.to_owned(), first));
        let _ = LeafNode::from((b.to_owned(), second));
        Self
    }
}
