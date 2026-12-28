use std::fmt::{Display, Formatter, Result as FmtResult};
use std::ops::Range;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

#[cfg(any(feature = "tool", feature = "host"))]
pub use cursor::{
    AddCursorRequest, ApplyMultiEditRequest, CursorMotion, CursorRange, CursorSelection,
    MoveCursorsRequest, MultiCursorPlugin, MultiCursorSet, MultiEditApplied, RopeBuffer,
};
#[cfg(any(feature = "tool", feature = "host"))]
pub use history::{
    BeginTransactionRequest, HistoryChanged, HistoryConfig, HistorySnapshot, HistoryStack,
    RedoRequest, UndoHistoryPlugin, UndoHistorySet, UndoRequest,
};
pub use iter::{RopeChars, RopeChunks};
pub use ops::{RopeInsert, RopeRemove};
pub use query::{
    ByteLen, ByteToChar, ByteToLine, CharAt, CharLen, CharToByte, CharToLine, LineCount, LineSlice,
    LineToByte, LineToChar,
};

use tree::{BuildLeaves, BuildTree, Node};

#[cfg(any(feature = "tool", feature = "host"))]
mod cursor;
#[cfg(any(feature = "tool", feature = "host"))]
mod history;
mod iter;
mod ops;
mod query;
mod tree;

#[derive(Clone, Debug, Default)]
pub struct Rope {
    root: Option<Node>,
}

#[derive(Clone, Copy, Debug)]
pub struct RopeSlice<'a> {
    rope: &'a Rope,
    start_byte: usize,
    end_byte: usize,
    start_char: usize,
    end_char: usize,
}

impl From<&str> for Rope {
    fn from(text: &str) -> Self {
        if text.is_empty() {
            return Self { root: None };
        }
        let mut leaves = Vec::new();
        let _ = BuildLeaves::from((text, &mut leaves));
        let mut root = None;
        let _ = BuildTree::from((&mut leaves, &mut root));
        Self { root }
    }
}

impl From<String> for Rope {
    fn from(text: String) -> Self {
        Self::from(text.as_str())
    }
}

impl From<&String> for Rope {
    fn from(text: &String) -> Self {
        Self::from(text.as_str())
    }
}

impl Display for Rope {
    fn fmt(&self, f: &mut Formatter<'_>) -> FmtResult {
        for chunk in RopeChunks::from(self) {
            f.write_str(chunk)?;
        }
        Ok(())
    }
}

impl PartialEq for Rope {
    fn eq(&self, other: &Self) -> bool {
        RopeSlice::from(self) == RopeSlice::from(other)
    }
}

impl Eq for Rope {}

impl PartialEq<str> for Rope {
    fn eq(&self, other: &str) -> bool {
        RopeSlice::from(self) == other
    }
}

impl PartialEq<&str> for Rope {
    fn eq(&self, other: &&str) -> bool {
        RopeSlice::from(self) == *other
    }
}

impl Serialize for Rope {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.to_string())
    }
}

impl<'de> Deserialize<'de> for Rope {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = <String as Deserialize>::deserialize(deserializer)?;
        Ok(Self::from(text))
    }
}

impl<'a> From<&'a Rope> for RopeSlice<'a> {
    fn from(rope: &'a Rope) -> Self {
        Self {
            rope,
            start_byte: 0,
            end_byte: ByteLen::from(rope).0,
            start_char: 0,
            end_char: CharLen::from(rope).0,
        }
    }
}

impl<'a> From<(&'a Rope, Range<usize>)> for RopeSlice<'a> {
    fn from((rope, range): (&'a Rope, Range<usize>)) -> Self {
        let total = CharLen::from(rope).0;
        let start_char = range.start.min(total);
        let end_char = range.end.min(total).max(start_char);
        let start_byte = CharToByte::from((rope, start_char)).0;
        let end_byte = if end_char == start_char {
            start_byte
        } else {
            CharToByte::from((rope, end_char)).0
        };
        Self {
            rope,
            start_byte,
            end_byte,
            start_char,
            end_char,
        }
    }
}

impl Display for RopeSlice<'_> {
    fn fmt(&self, f: &mut Formatter<'_>) -> FmtResult {
        for chunk in RopeChunks::from(*self) {
            f.write_str(chunk)?;
        }
        Ok(())
    }
}

impl PartialEq for RopeSlice<'_> {
    fn eq(&self, other: &Self) -> bool {
        if self.end_byte - self.start_byte != other.end_byte - other.start_byte {
            return false;
        }
        let mut left_chunks = RopeChunks::from(*self);
        let mut right_chunks = RopeChunks::from(*other);
        let mut left = left_chunks.next().unwrap_or("").as_bytes();
        let mut right = right_chunks.next().unwrap_or("").as_bytes();
        while !left.is_empty() || !right.is_empty() {
            let take = left.len().min(right.len());
            if take == 0 || left[..take] != right[..take] {
                return false;
            }
            left = &left[take..];
            right = &right[take..];
            if left.is_empty() {
                left = left_chunks.next().unwrap_or("").as_bytes();
            }
            if right.is_empty() {
                right = right_chunks.next().unwrap_or("").as_bytes();
            }
        }
        true
    }
}

impl Eq for RopeSlice<'_> {}

impl PartialEq<str> for RopeSlice<'_> {
    fn eq(&self, other: &str) -> bool {
        if self.end_byte - self.start_byte != other.len() {
            return false;
        }
        let mut rest = other;
        for chunk in RopeChunks::from(*self) {
            let Some(tail) = rest.strip_prefix(chunk) else {
                return false;
            };
            rest = tail;
        }
        rest.is_empty()
    }
}

impl PartialEq<&str> for RopeSlice<'_> {
    fn eq(&self, other: &&str) -> bool {
        *self == **other
    }
}

impl<'a> IntoIterator for RopeSlice<'a> {
    type Item = char;
    type IntoIter = RopeChars<'a>;

    fn into_iter(self) -> Self::IntoIter {
        RopeChars::from(self)
    }
}

impl<'a> IntoIterator for &'a Rope {
    type Item = char;
    type IntoIter = RopeChars<'a>;

    fn into_iter(self) -> Self::IntoIter {
        RopeChars::from(self)
    }
}
