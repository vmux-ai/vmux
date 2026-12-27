use super::tree::{Node, NodeData, NodeSummary};
use super::{Rope, RopeSlice};

pub struct RopeChunks<'a> {
    stack: Vec<(&'a Node, usize)>,
    current: Option<&'a str>,
    remaining: usize,
}

pub struct RopeChars<'a> {
    chunks: RopeChunks<'a>,
    current: &'a str,
}

impl<'a> From<&'a Rope> for RopeChunks<'a> {
    fn from(rope: &'a Rope) -> Self {
        Self::from(RopeSlice::from(rope))
    }
}

impl<'a> From<RopeSlice<'a>> for RopeChunks<'a> {
    fn from(slice: RopeSlice<'a>) -> Self {
        let total = slice.end_byte.saturating_sub(slice.start_byte);
        let Some(root) = slice.rope.root.as_ref() else {
            return Self {
                stack: Vec::new(),
                current: None,
                remaining: 0,
            };
        };
        if total == 0 {
            return Self {
                stack: Vec::new(),
                current: None,
                remaining: 0,
            };
        }
        let mut stack = Vec::new();
        let mut node = root;
        let mut rem_start = slice.start_byte;
        loop {
            match node.0.as_ref() {
                NodeData::Leaf { text, .. } => {
                    let start = rem_start.min(text.len());
                    let take = (text.len() - start).min(total);
                    let chunk = text.get(start..start + take).unwrap_or("");
                    return Self {
                        stack,
                        current: (!chunk.is_empty()).then_some(chunk),
                        remaining: total - take,
                    };
                }
                NodeData::Branch { children, .. } => {
                    let mut descended = false;
                    for (index, child) in children.iter().enumerate() {
                        let bytes = NodeSummary::from(child).0.bytes;
                        if bytes <= rem_start {
                            rem_start -= bytes;
                        } else {
                            if index + 1 < children.len() {
                                stack.push((node, index + 1));
                            }
                            node = child;
                            descended = true;
                            break;
                        }
                    }
                    if !descended {
                        return Self {
                            stack: Vec::new(),
                            current: None,
                            remaining: 0,
                        };
                    }
                }
            }
        }
    }
}

impl<'a> Iterator for RopeChunks<'a> {
    type Item = &'a str;

    fn next(&mut self) -> Option<Self::Item> {
        let out = self.current.take()?;
        if self.remaining == 0 {
            return Some(out);
        }
        while let Some((branch, next_index)) = self.stack.pop() {
            let NodeData::Branch { children, .. } = branch.0.as_ref() else {
                continue;
            };
            let Some(mut node) = children.get(next_index) else {
                continue;
            };
            if next_index + 1 < children.len() {
                self.stack.push((branch, next_index + 1));
            }
            loop {
                match node.0.as_ref() {
                    NodeData::Leaf { text, .. } => {
                        let take = text.len().min(self.remaining);
                        if take > 0 {
                            self.current = text.get(..take);
                            self.remaining -= take;
                        }
                        return Some(out);
                    }
                    NodeData::Branch { children, .. } => {
                        let Some(first) = children.first() else {
                            break;
                        };
                        if children.len() > 1 {
                            self.stack.push((node, 1));
                        }
                        node = first;
                    }
                }
            }
        }
        Some(out)
    }
}

impl<'a> From<&'a Rope> for RopeChars<'a> {
    fn from(rope: &'a Rope) -> Self {
        Self::from(RopeSlice::from(rope))
    }
}

impl<'a> From<RopeSlice<'a>> for RopeChars<'a> {
    fn from(slice: RopeSlice<'a>) -> Self {
        let mut chunks = RopeChunks::from(slice);
        let current = chunks.next().unwrap_or("");
        Self { chunks, current }
    }
}

impl Iterator for RopeChars<'_> {
    type Item = char;

    fn next(&mut self) -> Option<Self::Item> {
        while self.current.is_empty() {
            self.current = self.chunks.next()?;
        }
        let mut chars = self.current.chars();
        let ch = chars.next()?;
        self.current = chars.as_str();
        Some(ch)
    }
}
