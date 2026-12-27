use std::ops::Range;

use super::Rope;
use super::query::{CharLen, LeafCharToByte};
use super::tree::{
    BranchNode, LeafNode, LeafSplitIdx, MAX_CHILDREN, MAX_LEAF_BYTES, Node, NodeData, NodeHeight,
    NodeSummary, PairLeaves,
};

pub struct RopeInsert;

pub struct RopeRemove;

struct TreeSplit;

struct TreeConcat;

struct EndsWithCr(bool);

struct StartsWithLf(bool);

struct PushRightmostLf;

struct MergeBranchChildren;

struct JoinRight;

struct JoinLeft;

impl From<(&mut Rope, usize, &str)> for RopeInsert {
    fn from((rope, char_idx, text): (&mut Rope, usize, &str)) -> Self {
        if text.is_empty() {
            return Self;
        }
        let Some(root) = rope.root.take() else {
            *rope = Rope::from(text);
            return Self;
        };
        let total = NodeSummary::from(&root).0.chars;
        let at = char_idx.min(total);
        let inserted = Rope::from(text).root;
        if at == 0 {
            let mut merged = inserted;
            let _ = TreeConcat::from((&mut merged, Some(root)));
            rope.root = merged;
            return Self;
        }
        if at == total {
            let mut merged = Some(root);
            let _ = TreeConcat::from((&mut merged, inserted));
            rope.root = merged;
            return Self;
        }
        let mut left = None;
        let mut right = None;
        let _ = TreeSplit::from((&root, at, &mut left, &mut right));
        let _ = TreeConcat::from((&mut left, inserted));
        let _ = TreeConcat::from((&mut left, right));
        rope.root = left;
        Self
    }
}

impl From<(&mut Rope, Range<usize>)> for RopeRemove {
    fn from((rope, range): (&mut Rope, Range<usize>)) -> Self {
        let total = CharLen::from(&*rope).0;
        let start = range.start.min(total);
        let end = range.end.min(total);
        if start >= end {
            return Self;
        }
        let Some(root) = rope.root.take() else {
            return Self;
        };
        if start == 0 && end == total {
            rope.root = None;
            return Self;
        }
        let mut prefix = None;
        let mut right = None;
        let _ = TreeSplit::from((&root, end, &mut prefix, &mut right));
        let mut left = None;
        if let Some(prefix_node) = prefix {
            let mut dropped = None;
            let _ = TreeSplit::from((&prefix_node, start, &mut left, &mut dropped));
        }
        let _ = TreeConcat::from((&mut left, right));
        rope.root = left;
        Self
    }
}

impl From<(&Node, usize, &mut Option<Node>, &mut Option<Node>)> for TreeSplit {
    fn from(
        (node, char_idx, out_left, out_right): (&Node, usize, &mut Option<Node>, &mut Option<Node>),
    ) -> Self {
        let total = NodeSummary::from(node).0.chars;
        if char_idx == 0 {
            *out_left = None;
            *out_right = Some(node.clone());
            return Self;
        }
        if char_idx >= total {
            *out_left = Some(node.clone());
            *out_right = None;
            return Self;
        }
        match node.0.as_ref() {
            NodeData::Leaf { text, .. } => {
                let cut = LeafCharToByte::from((text.as_str(), char_idx)).0;
                let (head, tail) = text.split_at(cut);
                let _ = LeafNode::from((head.to_owned(), out_left));
                let _ = LeafNode::from((tail.to_owned(), out_right));
            }
            NodeData::Branch {
                height, children, ..
            } => {
                let mut acc = 0usize;
                let mut split_at = children.len();
                for (index, child) in children.iter().enumerate() {
                    let count = NodeSummary::from(child).0.chars;
                    if acc + count > char_idx {
                        split_at = index;
                        break;
                    }
                    acc += count;
                }
                let mut mid_left = None;
                let mut mid_right = None;
                if split_at < children.len() {
                    let _ = Self::from((
                        &children[split_at],
                        char_idx - acc,
                        &mut mid_left,
                        &mut mid_right,
                    ));
                }
                let mut left_tree = None;
                let _ = BranchNode::from((*height, children[..split_at].to_vec(), &mut left_tree));
                let _ = TreeConcat::from((&mut left_tree, mid_left));
                let mut right_tree = None;
                let right_start = (split_at + 1).min(children.len());
                let _ =
                    BranchNode::from((*height, children[right_start..].to_vec(), &mut right_tree));
                let mut combined_right = mid_right;
                let _ = TreeConcat::from((&mut combined_right, right_tree));
                *out_left = left_tree;
                *out_right = combined_right;
            }
        }
        Self
    }
}

impl From<&Node> for EndsWithCr {
    fn from(mut node: &Node) -> Self {
        loop {
            match node.0.as_ref() {
                NodeData::Leaf { text, .. } => return Self(text.as_bytes().last() == Some(&b'\r')),
                NodeData::Branch { children, .. } => {
                    let Some(last) = children.last() else {
                        return Self(false);
                    };
                    node = last;
                }
            }
        }
    }
}

impl From<&Node> for StartsWithLf {
    fn from(mut node: &Node) -> Self {
        loop {
            match node.0.as_ref() {
                NodeData::Leaf { text, .. } => {
                    return Self(text.as_bytes().first() == Some(&b'\n'));
                }
                NodeData::Branch { children, .. } => {
                    let Some(first) = children.first() else {
                        return Self(false);
                    };
                    node = first;
                }
            }
        }
    }
}

impl From<(&Node, &mut Option<Node>, &mut Option<Node>)> for PushRightmostLf {
    fn from((node, out_main, out_extra): (&Node, &mut Option<Node>, &mut Option<Node>)) -> Self {
        match node.0.as_ref() {
            NodeData::Leaf { text, .. } => {
                let mut extended = String::with_capacity(text.len() + 1);
                extended.push_str(text);
                extended.push('\n');
                if extended.len() <= MAX_LEAF_BYTES {
                    let _ = LeafNode::from((extended, out_main));
                    *out_extra = None;
                } else {
                    let cut = LeafSplitIdx::from((extended.as_str(), extended.len() / 2)).0;
                    let (a, b) = extended.split_at(cut);
                    let _ = LeafNode::from((a.to_owned(), out_main));
                    let _ = LeafNode::from((b.to_owned(), out_extra));
                }
            }
            NodeData::Branch {
                height, children, ..
            } => {
                let mut updated = children.clone();
                let Some(last) = updated.pop() else {
                    *out_main = Some(node.clone());
                    *out_extra = None;
                    return Self;
                };
                let mut new_last = None;
                let mut extra = None;
                let _ = Self::from((&last, &mut new_last, &mut extra));
                if let Some(item) = new_last {
                    updated.push(item);
                }
                if let Some(item) = extra {
                    updated.push(item);
                }
                let _ = MergeBranchChildren::from((*height, updated, out_main, out_extra));
            }
        }
        Self
    }
}

impl From<(u8, Vec<Node>, &mut Option<Node>, &mut Option<Node>)> for MergeBranchChildren {
    fn from(
        (height, mut children, out_main, out_extra): (
            u8,
            Vec<Node>,
            &mut Option<Node>,
            &mut Option<Node>,
        ),
    ) -> Self {
        if children.len() <= MAX_CHILDREN {
            let _ = BranchNode::from((height, children, out_main));
            *out_extra = None;
            return Self;
        }
        let split = children.len() / 2;
        let right = children.split_off(split);
        let _ = BranchNode::from((height, children, out_main));
        let _ = BranchNode::from((height, right, out_extra));
        Self
    }
}

impl From<(&Node, Node, &mut Option<Node>, &mut Option<Node>)> for JoinRight {
    fn from(
        (left, right, out_main, out_extra): (&Node, Node, &mut Option<Node>, &mut Option<Node>),
    ) -> Self {
        let left_h = NodeHeight::from(left).0;
        let right_h = NodeHeight::from(&right).0;
        let NodeData::Branch { children, .. } = left.0.as_ref() else {
            *out_main = Some(left.clone());
            *out_extra = Some(right);
            return Self;
        };
        let mut updated = children.clone();
        let Some(last) = updated.pop() else {
            *out_main = Some(right);
            *out_extra = None;
            return Self;
        };
        if left_h == right_h + 1 {
            match (last.0.as_ref(), right.0.as_ref()) {
                (NodeData::Leaf { text: a, .. }, NodeData::Leaf { text: b, .. }) => {
                    let mut p1 = None;
                    let mut p2 = None;
                    let _ = PairLeaves::from((a.as_str(), b.as_str(), &mut p1, &mut p2));
                    if let Some(item) = p1 {
                        updated.push(item);
                    }
                    if let Some(item) = p2 {
                        updated.push(item);
                    }
                }
                (
                    NodeData::Branch { children: ca, .. },
                    NodeData::Branch {
                        height: ch,
                        children: cb,
                        ..
                    },
                ) => {
                    let mut combined = ca.clone();
                    combined.extend(cb.iter().cloned());
                    let mut b1 = None;
                    let mut b2 = None;
                    let _ = MergeBranchChildren::from((*ch, combined, &mut b1, &mut b2));
                    if let Some(item) = b1 {
                        updated.push(item);
                    }
                    if let Some(item) = b2 {
                        updated.push(item);
                    }
                }
                _ => {
                    updated.push(last);
                    updated.push(right);
                }
            }
        } else {
            let mut sub_main = None;
            let mut sub_extra = None;
            let _ = Self::from((&last, right, &mut sub_main, &mut sub_extra));
            if let Some(item) = sub_main {
                updated.push(item);
            }
            if let Some(item) = sub_extra {
                updated.push(item);
            }
        }
        let _ = MergeBranchChildren::from((left_h, updated, out_main, out_extra));
        Self
    }
}

impl From<(Node, &Node, &mut Option<Node>, &mut Option<Node>)> for JoinLeft {
    fn from(
        (left, right, out_main, out_extra): (Node, &Node, &mut Option<Node>, &mut Option<Node>),
    ) -> Self {
        let left_h = NodeHeight::from(&left).0;
        let right_h = NodeHeight::from(right).0;
        let NodeData::Branch { children, .. } = right.0.as_ref() else {
            *out_main = Some(left);
            *out_extra = Some(right.clone());
            return Self;
        };
        let Some((first, tail)) = children.split_first() else {
            *out_main = Some(left);
            *out_extra = None;
            return Self;
        };
        let mut updated = Vec::with_capacity(children.len() + 1);
        if right_h == left_h + 1 {
            match (left.0.as_ref(), first.0.as_ref()) {
                (NodeData::Leaf { text: a, .. }, NodeData::Leaf { text: b, .. }) => {
                    let mut p1 = None;
                    let mut p2 = None;
                    let _ = PairLeaves::from((a.as_str(), b.as_str(), &mut p1, &mut p2));
                    if let Some(item) = p1 {
                        updated.push(item);
                    }
                    if let Some(item) = p2 {
                        updated.push(item);
                    }
                }
                (
                    NodeData::Branch {
                        height: ch,
                        children: ca,
                        ..
                    },
                    NodeData::Branch { children: cb, .. },
                ) => {
                    let mut combined = ca.clone();
                    combined.extend(cb.iter().cloned());
                    let mut b1 = None;
                    let mut b2 = None;
                    let _ = MergeBranchChildren::from((*ch, combined, &mut b1, &mut b2));
                    if let Some(item) = b1 {
                        updated.push(item);
                    }
                    if let Some(item) = b2 {
                        updated.push(item);
                    }
                }
                _ => {
                    updated.push(left);
                    updated.push(first.clone());
                }
            }
        } else {
            let mut sub_main = None;
            let mut sub_extra = None;
            let _ = Self::from((left, first, &mut sub_main, &mut sub_extra));
            if let Some(item) = sub_main {
                updated.push(item);
            }
            if let Some(item) = sub_extra {
                updated.push(item);
            }
        }
        updated.extend(tail.iter().cloned());
        let _ = MergeBranchChildren::from((right_h, updated, out_main, out_extra));
        Self
    }
}

impl From<(&mut Option<Node>, Option<Node>)> for TreeConcat {
    fn from((left_slot, right_opt): (&mut Option<Node>, Option<Node>)) -> Self {
        let Some(mut right) = right_opt else {
            return Self;
        };
        let Some(mut left) = left_slot.take() else {
            *left_slot = Some(right);
            return Self;
        };
        if EndsWithCr::from(&left).0 && StartsWithLf::from(&right).0 {
            let mut dropped_lf = None;
            let mut right_rest = None;
            let _ = TreeSplit::from((&right, 1, &mut dropped_lf, &mut right_rest));
            let mut main = None;
            let mut extra = None;
            let _ = PushRightmostLf::from((&left, &mut main, &mut extra));
            if let (Some(a), Some(b)) = (main.as_ref(), extra.as_ref()) {
                let h = NodeHeight::from(a).0.saturating_add(1);
                let _ = BranchNode::from((h, vec![a.clone(), b.clone()], &mut main));
            }
            if let Some(updated_left) = main {
                left = updated_left;
            }
            match right_rest {
                Some(rest) => right = rest,
                None => {
                    *left_slot = Some(left);
                    return Self;
                }
            }
        }
        let lh = NodeHeight::from(&left).0;
        let rh = NodeHeight::from(&right).0;
        let mut out_main = None;
        let mut out_extra = None;
        if lh == rh {
            match (left.0.as_ref(), right.0.as_ref()) {
                (NodeData::Leaf { text: a, .. }, NodeData::Leaf { text: b, .. }) => {
                    let _ =
                        PairLeaves::from((a.as_str(), b.as_str(), &mut out_main, &mut out_extra));
                }
                (NodeData::Branch { children: ca, .. }, NodeData::Branch { children: cb, .. }) => {
                    let mut combined = ca.clone();
                    combined.extend(cb.iter().cloned());
                    let _ =
                        MergeBranchChildren::from((lh, combined, &mut out_main, &mut out_extra));
                }
                _ => {
                    out_main = Some(left);
                    out_extra = Some(right);
                }
            }
        } else if lh > rh {
            let _ = JoinRight::from((&left, right, &mut out_main, &mut out_extra));
        } else {
            let _ = JoinLeft::from((left, &right, &mut out_main, &mut out_extra));
        }
        if let (Some(a), Some(b)) = (out_main.as_ref(), out_extra.as_ref()) {
            let h = NodeHeight::from(a).0.saturating_add(1);
            let _ = BranchNode::from((h, vec![a.clone(), b.clone()], left_slot));
        } else {
            *left_slot = out_main;
        }
        Self
    }
}
