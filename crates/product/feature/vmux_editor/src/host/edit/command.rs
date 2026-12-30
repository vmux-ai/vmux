use std::ops::Range;

pub use vmux_api::editor::{CursorPos, EditMode, SelSpan};

use crate::edit::ex::ExRange;
use crate::edit::text_object::TextObject;
use crate::shape::BufferShape;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MotionKind {
    Exclusive,
    Inclusive,
    Linewise,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Motion {
    Left,
    Right,
    LeftBounded,
    RightBounded,
    Up,
    Down,
    WordNext,
    WordPrev,
    WordEnd,
    BigWordNext,
    BigWordPrev,
    BigWordEnd,
    WordEndPrev,
    BigWordEndPrev,
    LineStart,
    FirstNonBlank,
    LineEnd,
    LastNonBlank,
    Column(usize),
    DocStart,
    DocEnd,
    PageUp,
    PageDown,
    HalfPageUp,
    HalfPageDown,
    ScreenTop,
    ScreenMiddle,
    ScreenBottom,
    NextLineStart,
    PrevLineStart,
    ParagraphPrev,
    ParagraphNext,
    MatchPair,
    FindChar { ch: char, forward: bool, till: bool },
    SearchNext { reverse: bool },
    GotoLine(u32),
}

impl From<Motion> for MotionKind {
    fn from(motion: Motion) -> Self {
        match motion {
            Motion::Up
            | Motion::Down
            | Motion::PageUp
            | Motion::PageDown
            | Motion::HalfPageUp
            | Motion::HalfPageDown
            | Motion::ScreenTop
            | Motion::ScreenMiddle
            | Motion::ScreenBottom
            | Motion::NextLineStart
            | Motion::PrevLineStart
            | Motion::DocStart
            | Motion::DocEnd
            | Motion::GotoLine(_) => MotionKind::Linewise,
            Motion::WordEnd
            | Motion::BigWordEnd
            | Motion::WordEndPrev
            | Motion::BigWordEndPrev
            | Motion::LastNonBlank
            | Motion::MatchPair => MotionKind::Inclusive,
            Motion::LineEnd => MotionKind::Exclusive,
            Motion::FindChar { forward, .. } if forward => MotionKind::Inclusive,
            _ => MotionKind::Exclusive,
        }
    }
}

impl From<Motion> for Option<bool> {
    fn from(motion: Motion) -> Self {
        Some(match motion {
            Motion::Left
            | Motion::LeftBounded
            | Motion::Up
            | Motion::PageUp
            | Motion::HalfPageUp
            | Motion::ParagraphPrev
            | Motion::WordPrev
            | Motion::BigWordPrev
            | Motion::WordEndPrev
            | Motion::BigWordEndPrev
            | Motion::LineStart
            | Motion::PrevLineStart
            | Motion::ScreenTop
            | Motion::DocStart => true,
            Motion::Right
            | Motion::RightBounded
            | Motion::Down
            | Motion::PageDown
            | Motion::HalfPageDown
            | Motion::ParagraphNext
            | Motion::WordNext
            | Motion::BigWordNext
            | Motion::WordEnd
            | Motion::BigWordEnd
            | Motion::LineEnd
            | Motion::LastNonBlank
            | Motion::NextLineStart
            | Motion::ScreenBottom
            | Motion::DocEnd => false,
            _ => return None,
        })
    }
}

impl From<Motion> for bool {
    fn from(motion: Motion) -> Self {
        matches!(
            motion,
            Motion::DocStart
                | Motion::DocEnd
                | Motion::GotoLine(_)
                | Motion::ParagraphPrev
                | Motion::ParagraphNext
                | Motion::MatchPair
                | Motion::ScreenTop
                | Motion::ScreenMiddle
                | Motion::ScreenBottom
                | Motion::SearchNext { .. }
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScrollPlacement {
    Top,
    Center,
    Bottom,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Operator {
    Delete,
    Change,
    Yank,
    Indent,
    Outdent,
    Upper,
    Lower,
    ToggleCase,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    Motion(Motion, usize),
    TextObject(TextObject),
    Line(usize),
    Selection,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EditCommand {
    Move(Motion),
    Select(Motion),
    InsertText(String),
    OvertypeText(String),
    ReplaceText(String),
    InsertNewline,
    InsertTab,
    DeleteBack,
    DeleteForward,
    DeleteWordBack,
    Op {
        operator: Operator,
        target: Target,
        register: Option<char>,
    },
    Put {
        before: bool,
        count: usize,
        register: Option<char>,
    },
    Paste,
    ReplaceChar {
        ch: char,
        count: usize,
    },
    JoinLines {
        count: usize,
        spaces: bool,
    },
    OpenLine {
        above: bool,
    },
    BeginBlockInsert {
        after: bool,
    },
    FinishBlockInsert {
        text: String,
    },
    UndoTime {
        forward: bool,
        count: usize,
    },
    Increment(i64),
    SwapSelectionEnds,
    SelectTextObject(TextObject),
    SetSearch {
        pattern: String,
        forward: bool,
    },
    SearchWord {
        forward: bool,
    },
    OpenFind {
        forward: bool,
    },
    OpenCommandLine,
    ClearSearchHighlight,
    Substitute {
        range: ExRange,
        pattern: String,
        replacement: String,
        all: bool,
    },
    ExDelete(ExRange),
    ExYank(ExRange),
    Reshape(BufferShape),
    SetMark(char),
    GotoMark {
        name: char,
        linewise: bool,
    },
    JumpList {
        back: bool,
        count: usize,
    },
    ChangeList {
        back: bool,
        count: usize,
    },
    ScrollViewport(i32),
    ScrollCursorTo(ScrollPlacement),
    SetMode(EditMode),
    Undo,
    Redo,
    Save,
    GotoDefinition,
    FindReferences,
    BeginRename,
    Hover,
    TriggerCompletion,
    FoldToggle,
    FoldOpen,
    FoldClose,
    FoldToggleRecursive,
    FoldAll,
    UnfoldAll,
    SelectAllOccurrences,
    CollapseCarets,
    AddCaretVertically(VerticalDirection),
}

#[derive(Clone, Copy)]
pub(crate) struct PreviewAllowed(pub(crate) bool);

impl From<&EditCommand> for PreviewAllowed {
    fn from(command: &EditCommand) -> Self {
        Self(matches!(
            command,
            EditCommand::Move(_)
                | EditCommand::Select(_)
                | EditCommand::SelectTextObject(_)
                | EditCommand::SwapSelectionEnds
                | EditCommand::SetSearch { .. }
                | EditCommand::SearchWord { .. }
                | EditCommand::OpenFind { .. }
                | EditCommand::ClearSearchHighlight
                | EditCommand::SetMark(_)
                | EditCommand::GotoMark { .. }
                | EditCommand::JumpList { .. }
                | EditCommand::ChangeList { .. }
                | EditCommand::ScrollViewport(_)
                | EditCommand::ScrollCursorTo(_)
                | EditCommand::SetMode(_)
                | EditCommand::GotoDefinition
                | EditCommand::FindReferences
                | EditCommand::Hover
                | EditCommand::FoldToggle
                | EditCommand::FoldOpen
                | EditCommand::FoldClose
                | EditCommand::Op {
                    operator: Operator::Yank,
                    ..
                }
                | EditCommand::ExYank(_)
        ))
    }
}

#[derive(Clone, Copy)]
pub(crate) struct HandlesModeTransition(pub(crate) bool);

impl From<(&EditCommand, EditMode)> for HandlesModeTransition {
    fn from((command, mode): (&EditCommand, EditMode)) -> Self {
        Self(
            matches!(command, EditCommand::SetMode(value) if *value == mode)
                || (mode == EditMode::Insert
                    && matches!(
                        command,
                        EditCommand::Op {
                            operator: Operator::Change,
                            ..
                        }
                    )),
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VerticalDirection {
    Up,
    Down,
}

#[cfg(test)]
pub(crate) struct IsPerCaret(pub(crate) bool);

#[cfg(test)]
impl From<&EditCommand> for IsPerCaret {
    fn from(command: &EditCommand) -> Self {
        Self(matches!(
            command,
            EditCommand::Move(_)
                | EditCommand::Select(_)
                | EditCommand::InsertText(_)
                | EditCommand::OvertypeText(_)
                | EditCommand::InsertNewline
                | EditCommand::InsertTab
                | EditCommand::DeleteBack
                | EditCommand::DeleteForward
                | EditCommand::DeleteWordBack
                | EditCommand::ReplaceChar { .. }
                | EditCommand::SelectTextObject(_)
                | EditCommand::SwapSelectionEnds
        ))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Selection {
    pub anchor: usize,
    pub head: usize,
}

impl Selection {
    pub fn caret(at: usize) -> Self {
        Self {
            anchor: at,
            head: at,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.anchor == self.head
    }

    pub fn range(&self) -> Range<usize> {
        if self.anchor <= self.head {
            self.anchor..self.head
        } else {
            self.head..self.anchor
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selection_range_normalizes_direction() {
        assert_eq!(Selection { anchor: 2, head: 5 }.range(), 2..5);
        assert_eq!(Selection { anchor: 5, head: 2 }.range(), 2..5);
    }

    #[test]
    fn caret_is_empty() {
        assert!(Selection::caret(3).is_empty());
        assert!(!Selection { anchor: 1, head: 2 }.is_empty());
    }

    #[test]
    fn mode_labels() {
        assert_eq!(EditMode::Normal.label(), "NORMAL");
        assert!(EditMode::VisualLine.is_visual());
        assert!(!EditMode::Insert.is_visual());
    }
}
