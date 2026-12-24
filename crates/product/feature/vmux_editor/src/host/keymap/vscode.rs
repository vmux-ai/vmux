use crate::edit::command::{EditCommand, EditMode, Motion, Operator, Target, VerticalDirection};
use crate::keymap::{KeyInput, Keymap};
use crate::platform::{EditorPlatform, Host};

use EditCommand::*;

#[derive(Default)]
pub struct VscodeKeymap;

struct VscodeKey<'a>(&'a KeyInput);

impl VscodeKey<'_> {
    fn selection_op(operator: Operator) -> EditCommand {
        EditCommand::Op {
            operator,
            target: Target::Selection,
            register: None,
        }
    }

    fn move_or_select(motion: Motion, select: bool) -> Vec<EditCommand> {
        if select {
            vec![Select(motion)]
        } else {
            vec![Move(motion)]
        }
    }

    fn handle_gui_chord(&self) -> Option<Vec<EditCommand>> {
        let k = self.0;
        let m = &k.mods;
        if !Host::vscode_gui_modifier(m) {
            return None;
        }
        if m.alt && !m.shift {
            return match k.key.as_str() {
                "ArrowUp" => Some(vec![AddCaretVertically(VerticalDirection::Up)]),
                "ArrowDown" => Some(vec![AddCaretVertically(VerticalDirection::Down)]),
                _ => None,
            };
        }
        if m.shift && !m.alt {
            match k.key.as_str() {
                "[" | "{" => return Some(vec![FoldClose]),
                "]" | "}" => return Some(vec![FoldOpen]),
                "0" | ")" => return Some(vec![FoldAll]),
                "j" | "J" => return Some(vec![UnfoldAll]),
                _ => {}
            }
        }
        if !m.alt {
            return match k.key.to_ascii_lowercase().as_str() {
                "c" => Some(vec![Self::selection_op(Operator::Yank)]),
                "x" => Some(vec![Self::selection_op(Operator::Delete)]),
                "v" => Some(vec![EditCommand::Paste]),
                "a" => Some(vec![Move(Motion::DocStart), Select(Motion::DocEnd)]),
                "s" => Some(vec![Save]),
                "z" if m.shift => Some(vec![Redo]),
                "z" => Some(vec![Undo]),
                "y" => Some(vec![Redo]),
                _ => None,
            };
        }
        None
    }

    fn handle_navigation_key(&self) -> Vec<EditCommand> {
        let k = self.0;
        let m = &k.mods;
        let sel = m.shift;
        match k.key.as_str() {
            "ArrowLeft" if m.word() => Self::move_or_select(Motion::WordPrev, sel),
            "ArrowRight" if m.word() => Self::move_or_select(Motion::WordNext, sel),
            "ArrowLeft" => Self::move_or_select(Motion::Left, sel),
            "ArrowRight" => Self::move_or_select(Motion::Right, sel),
            "ArrowUp" => Self::move_or_select(Motion::Up, sel),
            "ArrowDown" => Self::move_or_select(Motion::Down, sel),
            "Home" => Self::move_or_select(Motion::LineStart, sel),
            "End" => Self::move_or_select(Motion::LineEnd, sel),
            "PageUp" => Self::move_or_select(Motion::PageUp, sel),
            "PageDown" => Self::move_or_select(Motion::PageDown, sel),
            "Backspace" if m.word() => vec![DeleteWordBack],
            "Backspace" => vec![DeleteBack],
            "Delete" => vec![DeleteForward],
            "Enter" => vec![InsertNewline],
            "Tab" => vec![InsertTab],
            _ => vec![],
        }
    }
}

impl Keymap for VscodeKeymap {
    fn mode(&self) -> EditMode {
        EditMode::Insert
    }

    fn mode_label(&self) -> String {
        String::new()
    }

    fn handle(&mut self, k: &KeyInput) -> Vec<EditCommand> {
        if let Some(command) = k.lsp_action() {
            return vec![command];
        }
        if k.mods.ctrl && !k.mods.meta && !k.mods.alt && k.key == " " {
            return vec![TriggerCompletion];
        }
        if k.key == "Escape" {
            return vec![CollapseCarets];
        }
        let key = VscodeKey(k);
        if let Some(commands) = key.handle_gui_chord() {
            return commands;
        }
        if let Some(commands) = Host::vscode_platform_chord(k) {
            return commands;
        }
        if k.key == "Delete" && k.mods.word() {
            return vec![EditCommand::Op {
                operator: Operator::Delete,
                target: Target::Motion(Motion::WordNext, 1),
                register: None,
            }];
        }
        key.handle_navigation_key()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keymap::Mods;

    impl VscodeKeymap {
        fn key(k: &str, mods: Mods) -> KeyInput {
            KeyInput {
                key: k.into(),
                mods,
                repeat: false,
            }
        }
    }

    #[test]
    fn arrow_moves_shift_selects() {
        let mut km = VscodeKeymap;
        assert_eq!(
            km.handle(&VscodeKeymap::key("ArrowRight", Mods::default())),
            vec![EditCommand::Move(Motion::Right)]
        );
        let shift = Mods {
            shift: true,
            ..Default::default()
        };
        assert_eq!(
            km.handle(&VscodeKeymap::key("ArrowRight", shift)),
            vec![EditCommand::Select(Motion::Right)]
        );
    }

    #[test]
    fn the_gui_alt_arrows_add_a_caret() {
        let mut km = VscodeKeymap;
        let gui_alt = Mods {
            meta: true,
            alt: true,
            ..Default::default()
        };
        assert_eq!(
            km.handle(&VscodeKeymap::key("ArrowDown", gui_alt)),
            vec![EditCommand::AddCaretVertically(VerticalDirection::Down)]
        );
        assert_eq!(
            km.handle(&VscodeKeymap::key("ArrowUp", gui_alt)),
            vec![EditCommand::AddCaretVertically(VerticalDirection::Up)]
        );
        assert_eq!(
            km.handle(&VscodeKeymap::key("ArrowDown", Mods::default())),
            vec![EditCommand::Move(Motion::Down)]
        );
    }

    #[test]
    fn cmd_chords() {
        let mut km = VscodeKeymap;
        let cmd = Mods {
            meta: true,
            ..Default::default()
        };
        assert_eq!(
            km.handle(&VscodeKeymap::key("c", cmd)),
            vec![VscodeKey::selection_op(Operator::Yank)]
        );
        assert_eq!(
            km.handle(&VscodeKeymap::key("s", cmd)),
            vec![EditCommand::Save]
        );
        let cmd_shift = Mods {
            meta: true,
            shift: true,
            ..Default::default()
        };
        assert_eq!(
            km.handle(&VscodeKeymap::key("z", cmd_shift)),
            vec![EditCommand::Redo]
        );
    }

    #[test]
    fn cmd_shift_bracket_folds() {
        let mut km = VscodeKeymap;
        let cs = Mods {
            meta: true,
            shift: true,
            ..Default::default()
        };
        assert_eq!(
            km.handle(&VscodeKeymap::key("[", cs)),
            vec![EditCommand::FoldClose]
        );
        assert_eq!(
            km.handle(&VscodeKeymap::key("]", cs)),
            vec![EditCommand::FoldOpen]
        );
        assert_eq!(
            km.handle(&VscodeKeymap::key("J", cs)),
            vec![EditCommand::UnfoldAll]
        );
    }

    #[test]
    fn select_all_composes() {
        let mut km = VscodeKeymap;
        let cmd = Mods {
            meta: true,
            ..Default::default()
        };
        assert_eq!(
            km.handle(&VscodeKeymap::key("a", cmd)),
            vec![
                EditCommand::Move(Motion::DocStart),
                EditCommand::Select(Motion::DocEnd)
            ]
        );
    }

    #[test]
    fn word_backspace_and_delete_forward() {
        let mut km = VscodeKeymap;
        let word = Mods {
            alt: cfg!(target_os = "macos"),
            ctrl: !cfg!(target_os = "macos"),
            ..Default::default()
        };
        assert_eq!(
            km.handle(&VscodeKeymap::key("Backspace", word)),
            vec![DeleteWordBack]
        );
        assert_eq!(
            km.handle(&VscodeKeymap::key("Delete", word)),
            vec![Op {
                operator: Operator::Delete,
                target: Target::Motion(Motion::WordNext, 1),
                register: None
            }]
        );
        #[cfg(not(target_os = "macos"))]
        for (key, shift, expected) in [
            ("Home", false, Move(Motion::DocStart)),
            ("End", false, Move(Motion::DocEnd)),
            ("Home", true, Select(Motion::DocStart)),
            ("End", true, Select(Motion::DocEnd)),
        ] {
            let mods = Mods {
                ctrl: true,
                shift,
                ..Default::default()
            };
            assert_eq!(km.handle(&VscodeKeymap::key(key, mods)), vec![expected]);
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn ctrl_emacs_nav_macos() {
        let mut km = VscodeKeymap;
        let ctrl = Mods {
            ctrl: true,
            ..Default::default()
        };
        assert_eq!(
            km.handle(&VscodeKeymap::key("a", ctrl)),
            vec![EditCommand::Move(Motion::LineStart)]
        );
        assert_eq!(
            km.handle(&VscodeKeymap::key("e", ctrl)),
            vec![EditCommand::Move(Motion::LineEnd)]
        );
        assert_eq!(
            km.handle(&VscodeKeymap::key("f", ctrl)),
            vec![EditCommand::Move(Motion::Right)]
        );
        assert_eq!(
            km.handle(&VscodeKeymap::key("n", ctrl)),
            vec![EditCommand::Move(Motion::Down)]
        );
        assert_eq!(
            km.handle(&VscodeKeymap::key("p", ctrl)),
            vec![EditCommand::Move(Motion::Up)]
        );
        assert_eq!(
            km.handle(&VscodeKeymap::key("k", ctrl)),
            vec![EditCommand::Op {
                operator: Operator::Delete,
                target: Target::Motion(Motion::LineEnd, 1),
                register: None,
            }]
        );
        assert_eq!(
            km.handle(&VscodeKeymap::key("h", ctrl)),
            vec![EditCommand::DeleteBack]
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn ctrl_shift_extends_macos() {
        let mut km = VscodeKeymap;
        let cs = Mods {
            ctrl: true,
            shift: true,
            ..Default::default()
        };
        assert_eq!(
            km.handle(&VscodeKeymap::key("A", cs)),
            vec![EditCommand::Select(Motion::LineStart)]
        );
        assert_eq!(
            km.handle(&VscodeKeymap::key("E", cs)),
            vec![EditCommand::Select(Motion::LineEnd)]
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn ctrl_is_not_gui_on_macos() {
        let mut km = VscodeKeymap;
        let ctrl = Mods {
            ctrl: true,
            ..Default::default()
        };
        assert_eq!(
            km.handle(&VscodeKeymap::key("c", ctrl)),
            Vec::<EditCommand>::new()
        );
        let meta = Mods {
            meta: true,
            ..Default::default()
        };
        assert_eq!(
            km.handle(&VscodeKeymap::key("c", meta)),
            vec![VscodeKey::selection_op(Operator::Yank)]
        );
    }

    #[test]
    fn lsp_actions() {
        let mut km = VscodeKeymap;
        assert_eq!(
            km.handle(&VscodeKeymap::key("F12", Mods::default())),
            vec![EditCommand::GotoDefinition]
        );
        let shift = Mods {
            shift: true,
            ..Default::default()
        };
        assert_eq!(
            km.handle(&VscodeKeymap::key("F12", shift)),
            vec![EditCommand::FindReferences]
        );
        let ctrl = Mods {
            ctrl: true,
            ..Default::default()
        };
        assert_eq!(
            km.handle(&VscodeKeymap::key(" ", ctrl)),
            vec![EditCommand::TriggerCompletion]
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn cmd_arrow_line_doc_nav_macos() {
        let mut km = VscodeKeymap;
        let cmd = Mods {
            meta: true,
            ..Default::default()
        };
        assert_eq!(
            km.handle(&VscodeKeymap::key("ArrowLeft", cmd)),
            vec![EditCommand::Move(Motion::LineStart)]
        );
        assert_eq!(
            km.handle(&VscodeKeymap::key("ArrowRight", cmd)),
            vec![EditCommand::Move(Motion::LineEnd)]
        );
        assert_eq!(
            km.handle(&VscodeKeymap::key("ArrowUp", cmd)),
            vec![EditCommand::Move(Motion::DocStart)]
        );
        assert_eq!(
            km.handle(&VscodeKeymap::key("ArrowDown", cmd)),
            vec![EditCommand::Move(Motion::DocEnd)]
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn cmd_shift_arrow_selects_macos() {
        let mut km = VscodeKeymap;
        let cs = Mods {
            meta: true,
            shift: true,
            ..Default::default()
        };
        assert_eq!(
            km.handle(&VscodeKeymap::key("ArrowLeft", cs)),
            vec![EditCommand::Select(Motion::LineStart)]
        );
        assert_eq!(
            km.handle(&VscodeKeymap::key("ArrowDown", cs)),
            vec![EditCommand::Select(Motion::DocEnd)]
        );
    }
}
