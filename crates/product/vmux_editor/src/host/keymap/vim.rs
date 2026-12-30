use std::collections::HashMap;
use std::iter::repeat_n;
use std::mem;

use vmux_api::editor::KeyMapping;

use crate::edit::command::{EditCommand, EditMode, Motion, Operator, ScrollPlacement, Target};
use crate::edit::text_object::{TextObject, TextObjectKind};
use crate::keymap::mapping::Mappings;
use crate::keymap::{KeyInput, KeymapConfig};

use EditCommand::*;
pub(crate) use dispatch::VimDispatched;
pub(crate) use insert::RecordedDispatch;
pub(crate) use mapping::MappedDispatch;
#[cfg(test)]
pub(crate) use tests::Fixture;

mod dispatch;
mod insert;
mod mapping;
mod normal;
mod normal_prefix;
mod operator;
mod shortcuts;
#[cfg(test)]
mod tests;
mod visual;
mod visual_keys;
mod visual_ops;

#[derive(Clone, Copy, PartialEq, Eq)]
enum ObjectScope {
    Inner,
    Around,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PendingMark {
    Set,
    GotoExact,
    GotoLine,
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub(crate) struct Recorded {
    key: Option<KeyInput>,
    text: Option<String>,
}

impl From<KeyInput> for Recorded {
    fn from(input: KeyInput) -> Self {
        Self {
            key: Some(input),
            text: None,
        }
    }
}

impl From<String> for Recorded {
    fn from(text: String) -> Self {
        Self {
            key: None,
            text: Some(text),
        }
    }
}

#[derive(bevy_ecs::prelude::Component, Default, Clone)]
pub struct VimKeymap {
    pub(crate) applied_config: Option<KeymapConfig>,
    count: Option<usize>,
    op_count: Option<usize>,
    pending_op: Option<Operator>,
    pending_op_key: Option<char>,
    pending_object: Option<ObjectScope>,
    pending_find: Option<(bool, bool)>,
    last_find: Option<(char, bool, bool)>,
    register: Option<char>,
    register_pending: bool,
    replace_pending: bool,
    g_pending: bool,
    z_pending: bool,
    pub(crate) pending_change: Vec<Recorded>,
    last_change: Vec<Recorded>,
    pub(crate) in_change: bool,
    pub(crate) replaying: bool,
    macro_pending: Option<bool>,
    pub(crate) macro_record: Option<(char, Vec<Recorded>)>,
    macros: HashMap<char, Vec<Recorded>>,
    last_macro: Option<char>,
    insert_after_next: bool,
    mark_pending: Option<PendingMark>,
    pub(crate) block_insert: Option<bool>,
    pub(crate) block_text: String,
    pub(crate) mappings: Mappings,
    map_pending: Vec<KeyInput>,
}

pub(crate) struct VimInput<'a> {
    pub(crate) parser: &'a mut VimKeymap,
    pub(crate) mode: EditMode,
}

impl From<(&[KeyMapping], &str)> for VimKeymap {
    fn from((specs, leader): (&[KeyMapping], &str)) -> Self {
        Self {
            mappings: Mappings::from((specs, leader)),
            ..Self::default()
        }
    }
}

impl TryFrom<&str> for Motion {
    type Error = ();

    fn try_from(key: &str) -> Result<Self, Self::Error> {
        Ok(match key {
            "h" | "ArrowLeft" | "Backspace" => Self::LeftBounded,
            "l" | "ArrowRight" | " " => Self::RightBounded,
            "j" | "ArrowDown" => Self::Down,
            "k" | "ArrowUp" => Self::Up,
            "w" => Self::WordNext,
            "b" => Self::WordPrev,
            "e" => Self::WordEnd,
            "W" => Self::BigWordNext,
            "B" => Self::BigWordPrev,
            "E" => Self::BigWordEnd,
            "0" => Self::LineStart,
            "^" => Self::FirstNonBlank,
            "$" => Self::LineEnd,
            "{" => Self::ParagraphPrev,
            "}" => Self::ParagraphNext,
            "%" => Self::MatchPair,
            "n" => Self::SearchNext { reverse: false },
            "N" => Self::SearchNext { reverse: true },
            "H" => Self::ScreenTop,
            "M" => Self::ScreenMiddle,
            "L" => Self::ScreenBottom,
            "+" | "Enter" => Self::NextLineStart,
            "-" => Self::PrevLineStart,
            "_" => Self::FirstNonBlank,
            _ => return Err(()),
        })
    }
}

impl TryFrom<&str> for TextObjectKind {
    type Error = ();

    fn try_from(key: &str) -> Result<Self, Self::Error> {
        Ok(match key {
            "w" => Self::Word,
            "W" => Self::BigWord,
            "s" => Self::Sentence,
            "p" => Self::Paragraph,
            "(" | ")" | "b" => Self::Paren,
            "[" | "]" => Self::Bracket,
            "{" | "}" | "B" => Self::Brace,
            "<" | ">" => Self::Angle,
            "\"" => Self::DoubleQuote,
            "'" => Self::SingleQuote,
            "`" => Self::BackQuote,
            "t" => Self::Tag,
            _ => return Err(()),
        })
    }
}

impl TryFrom<(&mut VimInput<'_>, &str)> for EditCommand {
    type Error = ();

    fn try_from((input, key): (&mut VimInput<'_>, &str)) -> Result<Self, Self::Error> {
        Ok(match key {
            "x" | "X" | "D" | "C" | "s" | "S" | "Y" => {
                let n = input.take_count();
                if matches!(key, "C" | "s" | "S") {
                    input.enter_insert();
                }
                let (op, target) = match key {
                    "x" => (Operator::Delete, Target::Motion(Motion::Right, n)),
                    "X" => (Operator::Delete, Target::Motion(Motion::Left, n)),
                    "D" => (Operator::Delete, Target::Motion(Motion::LineEnd, 1)),
                    "C" => (Operator::Change, Target::Motion(Motion::LineEnd, 1)),
                    "s" => (Operator::Change, Target::Motion(Motion::Right, n)),
                    "S" => (Operator::Change, Target::Line(n)),
                    _ => (Operator::Yank, Target::Line(n)),
                };
                input.op(op, target)
            }
            "J" => JoinLines {
                count: input.take_count(),
                spaces: true,
            },
            "p" | "P" => {
                let count = input.take_count();
                Put {
                    before: key == "P",
                    count,
                    register: input.take_register(),
                }
            }
            "G" => Move(input.parser.count.take().map_or(Motion::DocEnd, |n| {
                Motion::GotoLine(n.saturating_sub(1) as u32)
            })),
            "|" => Move(Motion::Column(input.take_count())),
            "*" | "#" => SearchWord {
                forward: key == "*",
            },
            "K" => Hover,
            ":" => OpenCommandLine,
            "/" | "?" => OpenFind {
                forward: key == "/",
            },
            _ => return Err(()),
        })
    }
}

impl VimInput<'_> {
    pub(super) const MAX_COUNT: usize = 10_000;

    fn motion_for(key: &str) -> Option<Motion> {
        Motion::try_from(key).ok()
    }

    fn find_prefix(key: &str) -> Option<(bool, bool)> {
        Some(match key {
            "f" => (true, false),
            "F" => (false, false),
            "t" => (true, true),
            "T" => (false, true),
            _ => return None,
        })
    }

    fn g_operator(key: &str) -> Option<(Operator, char)> {
        Some(match key {
            "u" => (Operator::Lower, 'u'),
            "U" => (Operator::Upper, 'U'),
            "~" => (Operator::ToggleCase, '~'),
            _ => return None,
        })
    }

    fn text_object_kind(key: &str) -> Option<TextObjectKind> {
        TextObjectKind::try_from(key).ok()
    }

    fn single_char(key: &str) -> Option<char> {
        let mut chars = key.chars();
        let c = chars.next()?;
        chars.next().is_none().then_some(c)
    }

    fn take_count(&mut self) -> usize {
        self.parser.count.take().unwrap_or(1)
    }

    fn take_operator_count(&mut self) -> usize {
        let outer = self.parser.op_count.take().unwrap_or(1);
        let inner = self.parser.count.take().unwrap_or(1);
        outer.saturating_mul(inner).clamp(1, Self::MAX_COUNT)
    }

    fn take_register(&mut self) -> Option<char> {
        self.parser.register.take()
    }

    pub(crate) fn reset(&mut self) {
        let p = &mut *self.parser;
        (p.count, p.op_count, p.pending_op, p.pending_op_key) = (None, None, None, None);
        (p.pending_object, p.pending_find, p.register, p.block_insert) = (None, None, None, None);
        (p.register_pending, p.replace_pending) = (false, false);
        (p.g_pending, p.z_pending) = (false, false);
        p.block_text.clear();
    }

    fn awaits_literal_key(&self) -> bool {
        self.parser.pending_object.is_some()
            || self.parser.macro_pending.is_some()
            || self.parser.mark_pending.is_some()
            || self.parser.register_pending
            || self.parser.replace_pending
            || self.parser.g_pending
            || self.parser.z_pending
    }

    fn start_operator(&mut self, operator: Operator, key: char) {
        self.parser.pending_op = Some(operator);
        self.parser.pending_op_key = Some(key);
        self.parser.op_count = self.parser.count.take();
    }

    fn enter_insert(&mut self) {
        self.mode = EditMode::Insert;
    }

    fn op(&mut self, operator: Operator, target: Target) -> EditCommand {
        EditCommand::Op {
            operator,
            target,
            register: self.take_register(),
        }
    }

    fn motion_command(&mut self, m: Motion) -> Vec<EditCommand> {
        if let Some(operator) = self.parser.pending_op.take() {
            let count = self.take_operator_count();
            (self.parser.pending_op_key, self.parser.pending_object) = (None, None);
            if operator == Operator::Change {
                self.enter_insert();
            }
            return vec![self.op(operator, Target::Motion(m, count))];
        }
        let visual = matches!(
            self.mode,
            EditMode::Visual | EditMode::VisualLine | EditMode::VisualBlock
        );
        repeat_n(if visual { Select(m) } else { Move(m) }, self.take_count()).collect()
    }
}

#[derive(Clone, Copy)]
pub(super) struct VimIdle(pub(super) bool);

impl From<&VimInput<'_>> for VimIdle {
    fn from(input: &VimInput<'_>) -> Self {
        Self(
            input.parser.pending_op.is_none()
                && input.parser.pending_object.is_none()
                && input.parser.pending_find.is_none()
                && input.parser.macro_pending.is_none()
                && input.parser.mark_pending.is_none()
                && !input.parser.register_pending
                && !input.parser.replace_pending
                && !input.parser.g_pending
                && !input.parser.z_pending
                && input.parser.count.is_none()
                && input.parser.op_count.is_none(),
        )
    }
}

#[derive(Clone, Copy)]
pub(super) struct NormalKeyCommands;

impl From<(&mut VimInput<'_>, &str, &mut Vec<EditCommand>)> for NormalKeyCommands {
    fn from((input, key, out): (&mut VimInput<'_>, &str, &mut Vec<EditCommand>)) -> Self {
        if let Ok(command) = EditCommand::try_from((&mut *input, key)) {
            out.push(command);
            return Self;
        }
        match key {
            "i" | "a" | "I" | "A" | "o" | "O" => {
                input.enter_insert();
                match key {
                    "i" => out.push(SetMode(EditMode::Insert)),
                    "a" => out.extend([SetMode(EditMode::Insert), Move(Motion::Right)]),
                    "I" => out.extend([SetMode(EditMode::Insert), Move(Motion::FirstNonBlank)]),
                    "A" => out.extend([SetMode(EditMode::Insert), Move(Motion::LineEnd)]),
                    "o" => out.push(OpenLine { above: false }),
                    _ => out.push(OpenLine { above: true }),
                }
            }
            "~" => {
                let n = input.take_count();
                out.push(input.op(Operator::ToggleCase, Target::Motion(Motion::Right, n)));
                out.extend(repeat_n(Move(Motion::RightBounded), n));
            }
            "g" | "z" | "\"" | "r" | "@" | "m" | "`" | "'" => match key {
                "g" => input.parser.g_pending = true,
                "z" => input.parser.z_pending = true,
                "\"" => input.parser.register_pending = true,
                "r" => input.parser.replace_pending = true,
                "@" => input.parser.macro_pending = Some(false),
                "m" => input.parser.mark_pending = Some(PendingMark::Set),
                "`" => input.parser.mark_pending = Some(PendingMark::GotoExact),
                _ => input.parser.mark_pending = Some(PendingMark::GotoLine),
            },
            "R" | "v" | "V" => {
                let mode = match key {
                    "R" => EditMode::Replace,
                    "v" => EditMode::Visual,
                    _ => EditMode::VisualLine,
                };
                input.mode = mode;
                out.push(SetMode(mode));
            }
            "." if !input.parser.replaying => {
                let times = input.take_count();
                let body = mem::take(&mut input.parser.last_change);
                input.parser.replaying = true;
                for _ in 0..times.max(1) {
                    for recorded in &body {
                        if let Some(k) = &recorded.key {
                            let _ = VimDispatched::from((&mut *input, k, &mut *out));
                        } else if let Some(t) = &recorded.text {
                            if input.parser.block_insert.is_some() {
                                input.parser.block_text.push_str(t);
                            }
                            out.push(match input.mode == EditMode::Replace {
                                true => OvertypeText(t.clone()),
                                false => InsertText(t.clone()),
                            });
                        }
                    }
                }
                input.parser.replaying = false;
                input.parser.last_change = body;
            }
            "q" => {
                if let Some((reg, body)) = input.parser.macro_record.take() {
                    input.parser.macros.insert(reg, body);
                    input.parser.last_macro = Some(reg);
                } else {
                    input.parser.macro_pending = Some(true);
                }
            }
            "u" => out.extend(repeat_n(Undo, input.take_count())),
            "Escape" => {
                input.reset();
                out.push(CollapseCarets);
            }
            _ => {}
        }
        Self
    }
}
