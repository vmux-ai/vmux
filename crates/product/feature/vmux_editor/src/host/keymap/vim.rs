use crate::edit::command::{EditCommand, EditMode, Motion, Operator, ScrollPlacement, Target};
use crate::edit::text_object::{TextObject, TextObjectKind};
use crate::keymap::{KeyInput, Keymap};

use EditCommand::*;
#[cfg(test)]
pub(crate) use tests::Fixture;

mod dispatch;
mod insert;
mod mapping;
mod normal;
mod normal_edit;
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
struct Recorded {
    key: Option<KeyInput>,
    text: Option<String>,
}

impl Recorded {
    fn key(input: KeyInput) -> Self {
        Self {
            key: Some(input),
            text: None,
        }
    }

    fn text(text: String) -> Self {
        Self {
            key: None,
            text: Some(text),
        }
    }
}

#[derive(bevy::prelude::Component, Default, Clone)]
pub struct VimKeymap {
    pub(crate) applied_config: Option<crate::keymap::KeymapConfig>,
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
    pending_change: Vec<Recorded>,
    last_change: Vec<Recorded>,
    in_change: bool,
    replaying: bool,
    macro_pending: Option<bool>,
    macro_record: Option<(char, Vec<Recorded>)>,
    macros: std::collections::HashMap<char, Vec<Recorded>>,
    last_macro: Option<char>,
    insert_after_next: bool,
    mark_pending: Option<PendingMark>,
    block_insert: Option<bool>,
    block_text: String,
    mappings: crate::keymap::mapping::Mappings,
    map_pending: Vec<KeyInput>,
}

pub(super) struct VimInput<'a> {
    parser: &'a mut VimKeymap,
    mode: EditMode,
}

impl VimKeymap {
    pub fn with_mappings(specs: &[vmux_api::editor::KeyMapping], leader: &str) -> Self {
        Self {
            mappings: crate::keymap::mapping::Mappings::new(specs, leader),
            ..Self::default()
        }
    }
}

pub(crate) struct VimKeymapOps<'a>(#[allow(dead_code)] pub(crate) &'a VimKeymap);

impl VimKeymapOps<'_> {
    pub(crate) fn label(&self, mode: EditMode) -> String {
        mode.label().to_string()
    }
}

pub(crate) struct VimKeymapMut<'a>(pub(crate) &'a mut VimKeymap);

impl VimKeymapMut<'_> {
    pub(crate) fn decode(
        &mut self,
        mode: EditMode,
        input: &KeyInput,
    ) -> (Vec<EditCommand>, EditMode) {
        let mut decoder = VimInput {
            parser: self.0,
            mode,
        };
        let commands = decoder.handle(input);
        (commands, decoder.mode)
    }

    pub(crate) fn reject(&mut self, mode: EditMode) {
        VimInput {
            parser: self.0,
            mode,
        }
        .reset();
        self.0.pending_change.clear();
        self.0.in_change = false;
    }

    pub(crate) fn record(&mut self, mode: EditMode, text: &str) {
        VimInput {
            parser: self.0,
            mode,
        }
        .record_text(text);
    }

    pub(crate) fn pointer(&mut self, mode: EditMode, extend: bool) -> Option<EditCommand> {
        VimInput {
            parser: self.0,
            mode,
        }
        .pointer_selection_mode(extend)
    }
}

impl VimInput<'_> {
    pub(super) const MAX_COUNT: usize = 10_000;

    fn is_change(cmd: &EditCommand) -> bool {
        match cmd {
            EditCommand::Op { operator, .. } => *operator != Operator::Yank,
            EditCommand::Put { .. }
            | EditCommand::ReplaceChar { .. }
            | EditCommand::JoinLines { .. }
            | EditCommand::OpenLine { .. }
            | EditCommand::InsertText(_)
            | EditCommand::InsertNewline
            | EditCommand::InsertTab
            | EditCommand::DeleteBack
            | EditCommand::DeleteForward
            | EditCommand::DeleteWordBack => true,
            _ => false,
        }
    }

    fn motion_for(key: &str) -> Option<Motion> {
        Some(match key {
            "h" | "ArrowLeft" | "Backspace" => Motion::LeftBounded,
            "l" | "ArrowRight" | " " => Motion::RightBounded,
            "j" | "ArrowDown" => Motion::Down,
            "k" | "ArrowUp" => Motion::Up,
            "w" => Motion::WordNext,
            "b" => Motion::WordPrev,
            "e" => Motion::WordEnd,
            "W" => Motion::BigWordNext,
            "B" => Motion::BigWordPrev,
            "E" => Motion::BigWordEnd,
            "0" => Motion::LineStart,
            "^" => Motion::FirstNonBlank,
            "$" => Motion::LineEnd,
            "{" => Motion::ParagraphPrev,
            "}" => Motion::ParagraphNext,
            "%" => Motion::MatchPair,
            "n" => Motion::SearchNext { reverse: false },
            "N" => Motion::SearchNext { reverse: true },
            "H" => Motion::ScreenTop,
            "M" => Motion::ScreenMiddle,
            "L" => Motion::ScreenBottom,
            "+" | "Enter" => Motion::NextLineStart,
            "-" => Motion::PrevLineStart,
            "_" => Motion::FirstNonBlank,
            _ => return None,
        })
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

    fn operator_for(key: &str) -> Option<(Operator, char)> {
        Some(match key {
            "d" => (Operator::Delete, 'd'),
            "c" => (Operator::Change, 'c'),
            "y" => (Operator::Yank, 'y'),
            ">" => (Operator::Indent, '>'),
            "<" => (Operator::Outdent, '<'),
            "=" => (Operator::Indent, '='),
            _ => return None,
        })
    }

    fn text_object_kind(key: &str) -> Option<TextObjectKind> {
        Some(match key {
            "w" => TextObjectKind::Word,
            "W" => TextObjectKind::BigWord,
            "s" => TextObjectKind::Sentence,
            "p" => TextObjectKind::Paragraph,
            "(" | ")" | "b" => TextObjectKind::Paren,
            "[" | "]" => TextObjectKind::Bracket,
            "{" | "}" | "B" => TextObjectKind::Brace,
            "<" | ">" => TextObjectKind::Angle,
            "\"" => TextObjectKind::DoubleQuote,
            "'" => TextObjectKind::SingleQuote,
            "`" => TextObjectKind::BackQuote,
            "t" => TextObjectKind::Tag,
            _ => return None,
        })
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

    fn reset(&mut self) {
        self.parser.count = None;
        self.parser.op_count = None;
        self.parser.pending_op = None;
        self.parser.pending_op_key = None;
        self.parser.pending_object = None;
        self.parser.pending_find = None;
        self.parser.register = None;
        self.parser.register_pending = false;
        self.parser.replace_pending = false;
        self.parser.g_pending = false;
        self.parser.z_pending = false;
    }

    fn is_command_start(&self) -> bool {
        self.parser.pending_op.is_none()
            && self.parser.pending_object.is_none()
            && self.parser.pending_find.is_none()
            && self.parser.macro_pending.is_none()
            && self.parser.mark_pending.is_none()
            && !self.parser.register_pending
            && !self.parser.replace_pending
            && !self.parser.g_pending
            && !self.parser.z_pending
    }

    fn is_idle(&self) -> bool {
        self.is_command_start() && self.parser.count.is_none() && self.parser.op_count.is_none()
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
            self.parser.pending_op_key = None;
            self.parser.pending_object = None;
            if operator == Operator::Change {
                self.enter_insert();
            }
            return vec![self.op(operator, Target::Motion(m, count))];
        }
        let n = self.take_count();
        if self.mode.is_visual() {
            return std::iter::repeat_n(EditCommand::Select(m), n).collect();
        }
        std::iter::repeat_n(EditCommand::Move(m), n).collect()
    }

    fn normal_key(&mut self, key: &str) -> Vec<EditCommand> {
        if let Some(commands) = self.normal_edit_key(key) {
            return commands;
        }
        match key {
            "g" => {
                self.parser.g_pending = true;
                vec![]
            }
            "z" => {
                self.parser.z_pending = true;
                vec![]
            }
            "\"" => {
                self.parser.register_pending = true;
                vec![]
            }
            "r" => {
                self.parser.replace_pending = true;
                vec![]
            }
            "G" => {
                let cmd = match self.parser.count.take() {
                    Some(n) => Move(Motion::GotoLine(n.saturating_sub(1) as u32)),
                    None => Move(Motion::DocEnd),
                };
                vec![cmd]
            }
            "|" => vec![Move(Motion::Column(self.take_count()))],
            "." => {
                let times = self.take_count();
                let body = std::mem::take(&mut self.parser.last_change);
                let out = self.replay(&body, times);
                self.parser.last_change = body;
                out
            }
            "R" => {
                self.mode = EditMode::Replace;
                vec![SetMode(EditMode::Replace)]
            }
            "*" => vec![SearchWord { forward: true }],
            "#" => vec![SearchWord { forward: false }],
            "m" => {
                self.parser.mark_pending = Some(PendingMark::Set);
                vec![]
            }
            "`" => {
                self.parser.mark_pending = Some(PendingMark::GotoExact);
                vec![]
            }
            "'" => {
                self.parser.mark_pending = Some(PendingMark::GotoLine);
                vec![]
            }
            "q" => {
                if let Some((reg, body)) = self.parser.macro_record.take() {
                    self.parser.macros.insert(reg, body);
                    self.parser.last_macro = Some(reg);
                } else {
                    self.parser.macro_pending = Some(true);
                }
                vec![]
            }
            "@" => {
                self.parser.macro_pending = Some(false);
                vec![]
            }
            "K" => vec![Hover],
            "u" => std::iter::repeat_n(Undo, self.take_count()).collect(),
            "v" => {
                self.mode = EditMode::Visual;
                vec![SetMode(EditMode::Visual)]
            }
            "V" => {
                self.mode = EditMode::VisualLine;
                vec![SetMode(EditMode::VisualLine)]
            }
            ":" => vec![EditCommand::OpenCommandLine],
            "/" | "?" => {
                vec![EditCommand::OpenFind {
                    forward: key == "/",
                }]
            }
            "Escape" => {
                self.reset();
                vec![]
            }
            _ => vec![],
        }
    }
}

impl Keymap for VimInput<'_> {
    fn mode(&self) -> EditMode {
        self.mode
    }

    fn record_text(&mut self, text: &str) {
        if self.parser.replaying {
            return;
        }
        if let Some((_, body)) = self.parser.macro_record.as_mut() {
            body.push(Recorded::text(text.to_string()));
        }
        if self.parser.block_insert.is_some() {
            self.parser.block_text.push_str(text);
        }
        self.parser
            .pending_change
            .push(Recorded::text(text.to_string()));
        self.parser.in_change = true;
    }

    fn handle(&mut self, k: &KeyInput) -> Vec<EditCommand> {
        if self.parser.replaying {
            return self.dispatch(k);
        }
        if !self.parser.mappings.is_empty()
            && let Some(cmds) = self.route_through_mappings(k)
        {
            return cmds;
        }
        self.record_and_dispatch(k)
    }

    fn pointer_selection_mode(&mut self, extend: bool) -> Option<EditCommand> {
        match (extend, self.mode) {
            (true, EditMode::Normal) => {
                self.mode = EditMode::Visual;
                Some(EditCommand::SetMode(EditMode::Visual))
            }
            (false, mode) if mode.is_visual() => {
                self.mode = EditMode::Normal;
                Some(EditCommand::SetMode(EditMode::Normal))
            }
            _ => None,
        }
    }
}
