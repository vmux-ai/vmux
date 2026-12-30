use super::iter::RopeChunks;
use super::tree::{NodeData, NodeSummary};
use super::{Rope, RopeSlice};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ByteLen(pub usize);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CharLen(pub usize);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LineCount(pub usize);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LineToChar(pub usize);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CharToLine(pub usize);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LineToByte(pub usize);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ByteToLine(pub usize);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CharToByte(pub usize);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ByteToChar(pub usize);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CharAt(pub Option<char>);

#[derive(Clone, Copy, Debug)]
pub struct LineSlice<'a>(pub RopeSlice<'a>);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct LeafCharToByte(pub(super) usize);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct LeafByteToChar(usize);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct LeafLineStart(usize, usize);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct LeafCharToLine(usize);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct LeafByteToLine(usize);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct LineStartPos(usize, usize);

impl From<&Rope> for ByteLen {
    fn from(rope: &Rope) -> Self {
        Self(NodeSummary::from(&rope.root).0.bytes)
    }
}

impl From<RopeSlice<'_>> for ByteLen {
    fn from(slice: RopeSlice<'_>) -> Self {
        Self(slice.end_byte.saturating_sub(slice.start_byte))
    }
}

impl From<&Rope> for CharLen {
    fn from(rope: &Rope) -> Self {
        Self(NodeSummary::from(&rope.root).0.chars)
    }
}

impl From<RopeSlice<'_>> for CharLen {
    fn from(slice: RopeSlice<'_>) -> Self {
        Self(slice.end_char.saturating_sub(slice.start_char))
    }
}

impl From<&Rope> for LineCount {
    fn from(rope: &Rope) -> Self {
        Self(NodeSummary::from(&rope.root).0.breaks + 1)
    }
}

impl From<RopeSlice<'_>> for LineCount {
    fn from(slice: RopeSlice<'_>) -> Self {
        let mut breaks = 0usize;
        let mut prev_cr = false;
        for chunk in RopeChunks::from(slice) {
            for &byte in chunk.as_bytes() {
                if byte == b'\n' {
                    if !prev_cr {
                        breaks += 1;
                    }
                    prev_cr = false;
                } else if byte == b'\r' {
                    breaks += 1;
                    prev_cr = true;
                } else {
                    prev_cr = false;
                }
            }
        }
        Self(breaks + 1)
    }
}

impl From<(&str, usize)> for LeafCharToByte {
    fn from((text, char_idx): (&str, usize)) -> Self {
        if char_idx == 0 {
            return Self(0);
        }
        match text.char_indices().nth(char_idx) {
            Some((byte, _)) => Self(byte),
            None => Self(text.len()),
        }
    }
}

impl From<(&str, usize)> for LeafByteToChar {
    fn from((text, byte_idx): (&str, usize)) -> Self {
        let mut chars = 0usize;
        for (start, ch) in text.char_indices() {
            if start + ch.len_utf8() <= byte_idx {
                chars += 1;
            } else {
                break;
            }
        }
        Self(chars)
    }
}

impl From<(&str, usize)> for LeafLineStart {
    fn from((text, target_breaks): (&str, usize)) -> Self {
        if target_breaks == 0 {
            return Self(0, 0);
        }
        let mut seen = 0usize;
        let mut char_idx = 0usize;
        let mut iter = text.char_indices().peekable();
        while let Some((offset, ch)) = iter.next() {
            char_idx += 1;
            let mut byte_idx = offset + ch.len_utf8();
            if ch == '\n' {
                seen += 1;
                if seen == target_breaks {
                    return Self(byte_idx, char_idx);
                }
            } else if ch == '\r' {
                if iter.peek().is_some_and(|(_, next)| *next == '\n') {
                    let _ = iter.next();
                    char_idx += 1;
                    byte_idx += 1;
                }
                seen += 1;
                if seen == target_breaks {
                    return Self(byte_idx, char_idx);
                }
            }
        }
        Self(text.len(), char_idx)
    }
}

impl From<(&str, usize)> for LeafCharToLine {
    fn from((text, target_char): (&str, usize)) -> Self {
        let mut seen = 0usize;
        let mut char_idx = 0usize;
        let mut iter = text.chars().peekable();
        while let Some(ch) = iter.next() {
            char_idx += 1;
            if ch == '\n' {
                if char_idx <= target_char {
                    seen += 1;
                } else {
                    break;
                }
            } else if ch == '\r' {
                if iter.peek() == Some(&'\n') {
                    let _ = iter.next();
                    char_idx += 1;
                }
                if char_idx <= target_char {
                    seen += 1;
                } else {
                    break;
                }
            } else if char_idx >= target_char {
                break;
            }
        }
        Self(seen)
    }
}

impl From<(&str, usize)> for LeafByteToLine {
    fn from((text, target_byte): (&str, usize)) -> Self {
        let bytes = text.as_bytes();
        let mut seen = 0usize;
        let mut idx = 0usize;
        while idx < bytes.len() {
            match bytes[idx] {
                b'\n' => {
                    idx += 1;
                    if idx <= target_byte {
                        seen += 1;
                    } else {
                        break;
                    }
                }
                b'\r' => {
                    if bytes.get(idx + 1) == Some(&b'\n') {
                        idx += 2;
                    } else {
                        idx += 1;
                    }
                    if idx <= target_byte {
                        seen += 1;
                    } else {
                        break;
                    }
                }
                _ => {
                    idx += 1;
                    if idx >= target_byte {
                        break;
                    }
                }
            }
        }
        Self(seen)
    }
}

impl From<(&Rope, usize)> for LineStartPos {
    fn from((rope, line_idx): (&Rope, usize)) -> Self {
        if line_idx == 0 {
            return Self(0, 0);
        }
        let Some(root) = rope.root.as_ref() else {
            return Self(0, 0);
        };
        let total = NodeSummary::from(root).0;
        if line_idx > total.breaks {
            return Self(total.bytes, total.chars);
        }
        let mut node = root;
        let mut rem_breaks = line_idx;
        let mut acc_bytes = 0usize;
        let mut acc_chars = 0usize;
        loop {
            match node.0.as_ref() {
                NodeData::Leaf { text, .. } => {
                    let LeafLineStart(b, c) = LeafLineStart::from((text.as_str(), rem_breaks));
                    return Self(acc_bytes + b, acc_chars + c);
                }
                NodeData::Branch { children, .. } => {
                    let mut descended = false;
                    for child in children {
                        let s = NodeSummary::from(child).0;
                        if s.breaks < rem_breaks {
                            rem_breaks -= s.breaks;
                            acc_bytes += s.bytes;
                            acc_chars += s.chars;
                        } else {
                            node = child;
                            descended = true;
                            break;
                        }
                    }
                    if !descended {
                        return Self(acc_bytes, acc_chars);
                    }
                }
            }
        }
    }
}

impl From<(&Rope, usize)> for LineToChar {
    fn from((rope, line_idx): (&Rope, usize)) -> Self {
        Self(LineStartPos::from((rope, line_idx)).1)
    }
}

impl From<(&Rope, usize)> for LineToByte {
    fn from((rope, line_idx): (&Rope, usize)) -> Self {
        Self(LineStartPos::from((rope, line_idx)).0)
    }
}

impl From<(&Rope, usize)> for CharToLine {
    fn from((rope, char_idx): (&Rope, usize)) -> Self {
        let Some(root) = rope.root.as_ref() else {
            return Self(0);
        };
        let total = NodeSummary::from(root).0;
        if char_idx >= total.chars {
            return Self(total.breaks);
        }
        let mut node = root;
        let mut rem = char_idx;
        let mut acc_breaks = 0usize;
        loop {
            match node.0.as_ref() {
                NodeData::Leaf { text, .. } => {
                    return Self(acc_breaks + LeafCharToLine::from((text.as_str(), rem)).0);
                }
                NodeData::Branch { children, .. } => {
                    let mut descended = false;
                    for child in children {
                        let s = NodeSummary::from(child).0;
                        if s.chars <= rem {
                            rem -= s.chars;
                            acc_breaks += s.breaks;
                        } else {
                            node = child;
                            descended = true;
                            break;
                        }
                    }
                    if !descended {
                        return Self(acc_breaks);
                    }
                }
            }
        }
    }
}

impl From<(&Rope, usize)> for ByteToLine {
    fn from((rope, byte_idx): (&Rope, usize)) -> Self {
        let Some(root) = rope.root.as_ref() else {
            return Self(0);
        };
        let total = NodeSummary::from(root).0;
        if byte_idx >= total.bytes {
            return Self(total.breaks);
        }
        let mut node = root;
        let mut rem = byte_idx;
        let mut acc_breaks = 0usize;
        loop {
            match node.0.as_ref() {
                NodeData::Leaf { text, .. } => {
                    return Self(acc_breaks + LeafByteToLine::from((text.as_str(), rem)).0);
                }
                NodeData::Branch { children, .. } => {
                    let mut descended = false;
                    for child in children {
                        let s = NodeSummary::from(child).0;
                        if s.bytes <= rem {
                            rem -= s.bytes;
                            acc_breaks += s.breaks;
                        } else {
                            node = child;
                            descended = true;
                            break;
                        }
                    }
                    if !descended {
                        return Self(acc_breaks);
                    }
                }
            }
        }
    }
}

impl From<(&Rope, usize)> for CharToByte {
    fn from((rope, char_idx): (&Rope, usize)) -> Self {
        let Some(root) = rope.root.as_ref() else {
            return Self(0);
        };
        let total = NodeSummary::from(root).0;
        if char_idx >= total.chars {
            return Self(total.bytes);
        }
        let mut node = root;
        let mut rem = char_idx;
        let mut acc_bytes = 0usize;
        loop {
            match node.0.as_ref() {
                NodeData::Leaf { text, .. } => {
                    return Self(acc_bytes + LeafCharToByte::from((text.as_str(), rem)).0);
                }
                NodeData::Branch { children, .. } => {
                    let mut descended = false;
                    for child in children {
                        let s = NodeSummary::from(child).0;
                        if s.chars <= rem {
                            rem -= s.chars;
                            acc_bytes += s.bytes;
                        } else {
                            node = child;
                            descended = true;
                            break;
                        }
                    }
                    if !descended {
                        return Self(acc_bytes);
                    }
                }
            }
        }
    }
}

impl From<(&Rope, usize)> for ByteToChar {
    fn from((rope, byte_idx): (&Rope, usize)) -> Self {
        let Some(root) = rope.root.as_ref() else {
            return Self(0);
        };
        let total = NodeSummary::from(root).0;
        if byte_idx >= total.bytes {
            return Self(total.chars);
        }
        let mut node = root;
        let mut rem = byte_idx;
        let mut acc_chars = 0usize;
        loop {
            match node.0.as_ref() {
                NodeData::Leaf { text, .. } => {
                    return Self(acc_chars + LeafByteToChar::from((text.as_str(), rem)).0);
                }
                NodeData::Branch { children, .. } => {
                    let mut descended = false;
                    for child in children {
                        let s = NodeSummary::from(child).0;
                        if s.bytes <= rem {
                            rem -= s.bytes;
                            acc_chars += s.chars;
                        } else {
                            node = child;
                            descended = true;
                            break;
                        }
                    }
                    if !descended {
                        return Self(acc_chars);
                    }
                }
            }
        }
    }
}

impl From<(&Rope, usize)> for CharAt {
    fn from((rope, char_idx): (&Rope, usize)) -> Self {
        let Some(root) = rope.root.as_ref() else {
            return Self(None);
        };
        let total = NodeSummary::from(root).0;
        if char_idx >= total.chars {
            return Self(None);
        }
        let mut node = root;
        let mut rem = char_idx;
        loop {
            match node.0.as_ref() {
                NodeData::Leaf { text, .. } => return Self(text.chars().nth(rem)),
                NodeData::Branch { children, .. } => {
                    let mut descended = false;
                    for child in children {
                        let s = NodeSummary::from(child).0;
                        if s.chars <= rem {
                            rem -= s.chars;
                        } else {
                            node = child;
                            descended = true;
                            break;
                        }
                    }
                    if !descended {
                        return Self(None);
                    }
                }
            }
        }
    }
}

impl From<(RopeSlice<'_>, usize)> for CharAt {
    fn from((slice, char_idx): (RopeSlice<'_>, usize)) -> Self {
        let len = slice.end_char.saturating_sub(slice.start_char);
        if char_idx >= len {
            return Self(None);
        }
        Self::from((slice.rope, slice.start_char + char_idx))
    }
}

impl<'a> From<(&'a Rope, usize)> for LineSlice<'a> {
    fn from((rope, line_idx): (&'a Rope, usize)) -> Self {
        let total_lines = LineCount::from(rope).0;
        if line_idx >= total_lines {
            let total_bytes = ByteLen::from(rope).0;
            let total_chars = CharLen::from(rope).0;
            return Self(RopeSlice {
                rope,
                start_byte: total_bytes,
                end_byte: total_bytes,
                start_char: total_chars,
                end_char: total_chars,
            });
        }
        let LineStartPos(start_byte, start_char) = LineStartPos::from((rope, line_idx));
        let LineStartPos(end_byte, end_char) = LineStartPos::from((rope, line_idx + 1));
        Self(RopeSlice {
            rope,
            start_byte,
            end_byte,
            start_char,
            end_char,
        })
    }
}
