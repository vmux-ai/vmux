use super::iter::RopeChunks;
use super::query::{
    ByteLen, ByteToChar, ByteToLine, CharAt, CharLen, CharToByte, LineCount, LineToChar,
};
use super::tree::{NodeData, NodeSummary};
use super::{Rope, RopeSlice};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct LspPoint {
    pub line: u32,
    pub utf16_col: u32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Utf16Len(pub usize);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CharToUtf16(pub usize);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Utf16ToChar(pub usize);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ByteToUtf16(pub usize);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Utf16ToByte(pub usize);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ByteToLspPoint(pub LspPoint);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LspPointToByte(pub usize);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct LeafCharToUtf16(usize);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct LeafUtf16ToChar(usize);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct LeafByteToUtf16(usize);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct LeafUtf16ToByte(usize);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct LineEndChar(usize);

impl From<&Rope> for Utf16Len {
    fn from(rope: &Rope) -> Self {
        Self(NodeSummary::from(&rope.root).0.utf16)
    }
}

impl From<RopeSlice<'_>> for Utf16Len {
    fn from(slice: RopeSlice<'_>) -> Self {
        let mut units = 0usize;
        for chunk in RopeChunks::from(slice) {
            for ch in chunk.chars() {
                units += ch.len_utf16();
            }
        }
        Self(units)
    }
}

impl From<(&str, usize)> for LeafCharToUtf16 {
    fn from((text, char_idx): (&str, usize)) -> Self {
        let mut units = 0usize;
        for ch in text.chars().take(char_idx) {
            units += ch.len_utf16();
        }
        Self(units)
    }
}

impl From<(&str, usize)> for LeafUtf16ToChar {
    fn from((text, utf16_idx): (&str, usize)) -> Self {
        let mut chars = 0usize;
        let mut units = 0usize;
        for ch in text.chars() {
            let step = ch.len_utf16();
            if units + step <= utf16_idx {
                units += step;
                chars += 1;
            } else {
                break;
            }
        }
        Self(chars)
    }
}

impl From<(&str, usize)> for LeafByteToUtf16 {
    fn from((text, byte_idx): (&str, usize)) -> Self {
        let mut units = 0usize;
        for (start, ch) in text.char_indices() {
            if start + ch.len_utf8() <= byte_idx {
                units += ch.len_utf16();
            } else {
                break;
            }
        }
        Self(units)
    }
}

impl From<(&str, usize)> for LeafUtf16ToByte {
    fn from((text, utf16_idx): (&str, usize)) -> Self {
        let mut bytes = 0usize;
        let mut units = 0usize;
        for ch in text.chars() {
            let step = ch.len_utf16();
            if units + step <= utf16_idx {
                units += step;
                bytes += ch.len_utf8();
            } else {
                break;
            }
        }
        Self(bytes)
    }
}

impl From<(&Rope, usize)> for LineEndChar {
    fn from((rope, line_idx): (&Rope, usize)) -> Self {
        let total_lines = LineCount::from(rope).0;
        if line_idx + 1 >= total_lines {
            return Self(CharLen::from(rope).0);
        }
        let next_start = LineToChar::from((rope, line_idx + 1)).0;
        if next_start == 0 {
            return Self(0);
        }
        match CharAt::from((rope, next_start - 1)).0 {
            Some('\n') => {
                if next_start >= 2 && CharAt::from((rope, next_start - 2)).0 == Some('\r') {
                    Self(next_start - 2)
                } else {
                    Self(next_start - 1)
                }
            }
            Some('\r') => Self(next_start - 1),
            _ => Self(next_start),
        }
    }
}

impl From<(&Rope, usize)> for CharToUtf16 {
    fn from((rope, char_idx): (&Rope, usize)) -> Self {
        let Some(root) = rope.root.as_ref() else {
            return Self(0);
        };
        let total = NodeSummary::from(root).0;
        if char_idx >= total.chars {
            return Self(total.utf16);
        }
        let mut node = root;
        let mut rem = char_idx;
        let mut acc_utf16 = 0usize;
        loop {
            match node.0.as_ref() {
                NodeData::Leaf { text, .. } => {
                    return Self(acc_utf16 + LeafCharToUtf16::from((text.as_str(), rem)).0);
                }
                NodeData::Branch { children, .. } => {
                    let mut descended = false;
                    for child in children {
                        let s = NodeSummary::from(child).0;
                        if s.chars <= rem {
                            rem -= s.chars;
                            acc_utf16 += s.utf16;
                        } else {
                            node = child;
                            descended = true;
                            break;
                        }
                    }
                    if !descended {
                        return Self(acc_utf16);
                    }
                }
            }
        }
    }
}

impl From<(&Rope, usize)> for Utf16ToChar {
    fn from((rope, utf16_idx): (&Rope, usize)) -> Self {
        let Some(root) = rope.root.as_ref() else {
            return Self(0);
        };
        let total = NodeSummary::from(root).0;
        if utf16_idx >= total.utf16 {
            return Self(total.chars);
        }
        let mut node = root;
        let mut rem = utf16_idx;
        let mut acc_chars = 0usize;
        loop {
            match node.0.as_ref() {
                NodeData::Leaf { text, .. } => {
                    return Self(acc_chars + LeafUtf16ToChar::from((text.as_str(), rem)).0);
                }
                NodeData::Branch { children, .. } => {
                    let mut descended = false;
                    for child in children {
                        let s = NodeSummary::from(child).0;
                        if s.utf16 <= rem {
                            rem -= s.utf16;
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

impl From<(&Rope, usize)> for ByteToUtf16 {
    fn from((rope, byte_idx): (&Rope, usize)) -> Self {
        let Some(root) = rope.root.as_ref() else {
            return Self(0);
        };
        let total = NodeSummary::from(root).0;
        if byte_idx >= total.bytes {
            return Self(total.utf16);
        }
        let mut node = root;
        let mut rem = byte_idx;
        let mut acc_utf16 = 0usize;
        loop {
            match node.0.as_ref() {
                NodeData::Leaf { text, .. } => {
                    return Self(acc_utf16 + LeafByteToUtf16::from((text.as_str(), rem)).0);
                }
                NodeData::Branch { children, .. } => {
                    let mut descended = false;
                    for child in children {
                        let s = NodeSummary::from(child).0;
                        if s.bytes <= rem {
                            rem -= s.bytes;
                            acc_utf16 += s.utf16;
                        } else {
                            node = child;
                            descended = true;
                            break;
                        }
                    }
                    if !descended {
                        return Self(acc_utf16);
                    }
                }
            }
        }
    }
}

impl From<(&Rope, usize)> for Utf16ToByte {
    fn from((rope, utf16_idx): (&Rope, usize)) -> Self {
        let Some(root) = rope.root.as_ref() else {
            return Self(0);
        };
        let total = NodeSummary::from(root).0;
        if utf16_idx >= total.utf16 {
            return Self(total.bytes);
        }
        let mut node = root;
        let mut rem = utf16_idx;
        let mut acc_bytes = 0usize;
        loop {
            match node.0.as_ref() {
                NodeData::Leaf { text, .. } => {
                    return Self(acc_bytes + LeafUtf16ToByte::from((text.as_str(), rem)).0);
                }
                NodeData::Branch { children, .. } => {
                    let mut descended = false;
                    for child in children {
                        let s = NodeSummary::from(child).0;
                        if s.utf16 <= rem {
                            rem -= s.utf16;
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

impl From<(&Rope, usize)> for ByteToLspPoint {
    fn from((rope, byte_idx): (&Rope, usize)) -> Self {
        let clamped = byte_idx.min(ByteLen::from(rope).0);
        let ch = ByteToChar::from((rope, clamped)).0;
        let snapped = CharToByte::from((rope, ch)).0;
        let line = ByteToLine::from((rope, snapped)).0;
        let line_start_char = LineToChar::from((rope, line)).0;
        let line_end_char = LineEndChar::from((rope, line)).0;
        let line_start_utf16 = CharToUtf16::from((rope, line_start_char)).0;
        let line_end_utf16 = CharToUtf16::from((rope, line_end_char)).0;
        let pos_utf16 = ByteToUtf16::from((rope, snapped)).0.min(line_end_utf16);
        Self(LspPoint {
            line: line as u32,
            utf16_col: pos_utf16.saturating_sub(line_start_utf16) as u32,
        })
    }
}

impl From<(&Rope, LspPoint)> for LspPointToByte {
    fn from((rope, point): (&Rope, LspPoint)) -> Self {
        let total_lines = LineCount::from(rope).0;
        let line = point.line as usize;
        if line >= total_lines {
            return Self(ByteLen::from(rope).0);
        }
        let line_start_char = LineToChar::from((rope, line)).0;
        let line_end_char = LineEndChar::from((rope, line)).0;
        let line_start_utf16 = CharToUtf16::from((rope, line_start_char)).0;
        let line_end_utf16 = CharToUtf16::from((rope, line_end_char)).0;
        let target_utf16 = line_start_utf16
            .saturating_add(point.utf16_col as usize)
            .min(line_end_utf16);
        Self(Utf16ToByte::from((rope, target_utf16)).0)
    }
}
