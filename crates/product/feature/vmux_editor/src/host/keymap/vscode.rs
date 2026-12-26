use crate::edit::command::{EditCommand, Motion, Operator, Target};
use crate::keymap::KeyInput;
use crate::platform::{EditorPlatform, Host};

use EditCommand::*;

pub(crate) struct VscodeKey<'a>(pub(crate) &'a KeyInput);

impl VscodeKey<'_> {
    pub(crate) fn handle(&self) -> Vec<EditCommand> {
        let k = self.0;
        if k.key == "Escape" {
            return vec![CollapseCarets];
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
        self.handle_navigation_key()
    }

    fn move_or_select(motion: Motion, select: bool) -> Vec<EditCommand> {
        if select {
            vec![Select(motion)]
        } else {
            vec![Move(motion)]
        }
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keymap::Mods;

    fn handle(k: &str, mods: Mods) -> Vec<EditCommand> {
        let input = KeyInput {
            key: k.into(),
            mods,
            repeat: false,
        };
        VscodeKey(&input).handle()
    }

    #[test]
    fn arrow_moves_shift_selects() {
        assert_eq!(
            handle("ArrowRight", Mods::default()),
            vec![EditCommand::Move(Motion::Right)]
        );
        let shift = Mods {
            shift: true,
            ..Default::default()
        };
        assert_eq!(
            handle("ArrowRight", shift),
            vec![EditCommand::Select(Motion::Right)]
        );
    }

    #[test]
    fn declarative_editor_shortcuts_are_not_hardcoded_in_vscode_key() {
        let cmd = Mods {
            meta: true,
            ..Default::default()
        };
        let cmd_shift = Mods {
            meta: true,
            shift: true,
            ..Default::default()
        };
        let ctrl = Mods {
            ctrl: true,
            ..Default::default()
        };
        assert!(handle("s", cmd).is_empty());
        assert!(handle("z", cmd).is_empty());
        assert!(handle("z", cmd_shift).is_empty());
        assert!(handle("c", cmd).is_empty());
        assert!(handle("a", cmd).is_empty());
        assert!(handle("[", cmd_shift).is_empty());
        assert!(handle("F12", Mods::default()).is_empty());
        assert!(handle("F2", Mods::default()).is_empty());
        assert!(handle(" ", ctrl).is_empty());
    }

    #[test]
    fn word_backspace_and_delete_forward() {
        let word = Mods {
            alt: cfg!(target_os = "macos"),
            ctrl: !cfg!(target_os = "macos"),
            ..Default::default()
        };
        assert_eq!(handle("Backspace", word), vec![DeleteWordBack]);
        assert_eq!(
            handle("Delete", word),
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
            assert_eq!(handle(key, mods), vec![expected]);
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn ctrl_emacs_nav_macos() {
        let ctrl = Mods {
            ctrl: true,
            ..Default::default()
        };
        assert_eq!(
            handle("a", ctrl),
            vec![EditCommand::Move(Motion::LineStart)]
        );
        assert_eq!(handle("e", ctrl), vec![EditCommand::Move(Motion::LineEnd)]);
        assert_eq!(handle("f", ctrl), vec![EditCommand::Move(Motion::Right)]);
        assert_eq!(handle("n", ctrl), vec![EditCommand::Move(Motion::Down)]);
        assert_eq!(handle("p", ctrl), vec![EditCommand::Move(Motion::Up)]);
        assert_eq!(
            handle("k", ctrl),
            vec![EditCommand::Op {
                operator: Operator::Delete,
                target: Target::Motion(Motion::LineEnd, 1),
                register: None,
            }]
        );
        assert_eq!(handle("h", ctrl), vec![EditCommand::DeleteBack]);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn ctrl_shift_extends_macos() {
        let cs = Mods {
            ctrl: true,
            shift: true,
            ..Default::default()
        };
        assert_eq!(
            handle("A", cs),
            vec![EditCommand::Select(Motion::LineStart)]
        );
        assert_eq!(handle("E", cs), vec![EditCommand::Select(Motion::LineEnd)]);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn cmd_arrow_line_doc_nav_macos() {
        let cmd = Mods {
            meta: true,
            ..Default::default()
        };
        assert_eq!(
            handle("ArrowLeft", cmd),
            vec![EditCommand::Move(Motion::LineStart)]
        );
        assert_eq!(
            handle("ArrowRight", cmd),
            vec![EditCommand::Move(Motion::LineEnd)]
        );
        assert_eq!(
            handle("ArrowUp", cmd),
            vec![EditCommand::Move(Motion::DocStart)]
        );
        assert_eq!(
            handle("ArrowDown", cmd),
            vec![EditCommand::Move(Motion::DocEnd)]
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn cmd_shift_arrow_selects_macos() {
        let cs = Mods {
            meta: true,
            shift: true,
            ..Default::default()
        };
        assert_eq!(
            handle("ArrowLeft", cs),
            vec![EditCommand::Select(Motion::LineStart)]
        );
        assert_eq!(
            handle("ArrowDown", cs),
            vec![EditCommand::Select(Motion::DocEnd)]
        );
    }
}
