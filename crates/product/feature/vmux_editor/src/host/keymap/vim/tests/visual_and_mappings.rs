use super::*;

#[test]
fn ctrl_o_runs_one_normal_command_then_returns_to_insert() {
    let mut km = Fixture::default();
    km.run(&["i"]);
    assert_eq!(
        km.handle(&Fixture::chord("o", Fixture::ctrl())),
        vec![EditCommand::SetMode(EditMode::Normal)]
    );
    assert_eq!(km.mode(), EditMode::Normal);
    assert_eq!(
        km.run(&["$"]),
        vec![
            EditCommand::Move(Motion::LineEnd),
            EditCommand::SetMode(EditMode::Insert),
        ]
    );
    assert_eq!(km.mode(), EditMode::Insert);
}

#[test]
fn ctrl_o_then_a_search_key_leaves_the_find_bar_owning_the_keys() {
    for (key, forward) in [("/", true), ("?", false)] {
        let mut km = Fixture::default();
        km.run(&["i"]);
        km.handle(&Fixture::chord("o", Fixture::ctrl()));
        assert_eq!(
            km.run(&[key]),
            vec![EditCommand::OpenFind { forward }],
            "{key} must not also hand the editor back to insert mode"
        );
        assert_eq!(km.mode(), EditMode::Normal);
    }
}

#[test]
fn scroll_chords_do_not_fire_while_inserting() {
    let mut km = Fixture::default();
    km.run(&["i"]);
    assert_eq!(km.handle(&Fixture::chord("e", Fixture::ctrl())), vec![]);
}

#[test]
fn search_repeat_and_word_search_bindings() {
    let mut km = Fixture::default();
    assert_eq!(
        km.run(&["n"]),
        vec![EditCommand::Move(Motion::SearchNext { reverse: false })]
    );
    assert_eq!(
        km.run(&["N"]),
        vec![EditCommand::Move(Motion::SearchNext { reverse: true })]
    );
    assert_eq!(
        km.run(&["*"]),
        vec![EditCommand::SearchWord { forward: true }]
    );
    assert_eq!(
        km.run(&["#"]),
        vec![EditCommand::SearchWord { forward: false }]
    );
}

#[test]
fn an_operator_can_target_the_next_match() {
    let mut km = Fixture::default();
    assert_eq!(
        km.run(&["d", "n"]),
        vec![Fixture::op(
            Operator::Delete,
            Target::Motion(Motion::SearchNext { reverse: false }, 1)
        )]
    );
}

#[test]
fn mark_bindings_set_and_recall() {
    let mut km = Fixture::default();
    assert_eq!(km.run(&["m", "a"]), vec![EditCommand::SetMark('a')]);
    assert_eq!(
        km.run(&["`", "a"]),
        vec![EditCommand::GotoMark {
            name: 'a',
            linewise: false
        }]
    );
    assert_eq!(
        km.run(&["'", "a"]),
        vec![EditCommand::GotoMark {
            name: 'a',
            linewise: true
        }]
    );
}

#[test]
fn jump_and_change_list_bindings() {
    let mut km = Fixture::default();
    assert_eq!(
        km.handle(&Fixture::chord("o", Fixture::ctrl())),
        vec![EditCommand::JumpList {
            back: true,
            count: 1
        }]
    );
    assert_eq!(
        km.handle(&Fixture::chord("i", Fixture::ctrl())),
        vec![EditCommand::JumpList {
            back: false,
            count: 1
        }]
    );
    assert_eq!(
        km.run(&["g", ";"]),
        vec![EditCommand::ChangeList {
            back: true,
            count: 1
        }]
    );
}

#[test]
fn a_mark_key_is_not_read_as_a_quote_object() {
    let mut km = Fixture::default();
    assert_eq!(
        km.run(&["d", "i", "'"]),
        vec![Fixture::op(
            Operator::Delete,
            Fixture::object(TextObjectKind::SingleQuote, false, 1)
        )]
    );
}

#[test]
fn count_repeats_motion() {
    let mut km = Fixture::default();
    assert_eq!(
        km.run(&["3", "j"]),
        vec![
            EditCommand::Move(Motion::Down),
            EditCommand::Move(Motion::Down),
            EditCommand::Move(Motion::Down)
        ]
    );
}

#[test]
fn register_prefix_routes_yank_and_put() {
    let mut km = Fixture::default();
    assert_eq!(
        km.run(&["\"", "a", "y", "y"]),
        vec![EditCommand::Op {
            operator: Operator::Yank,
            target: Target::Line(1),
            register: Some('a'),
        }]
    );
    assert_eq!(
        km.run(&["\"", "a", "p"]),
        vec![EditCommand::Put {
            before: false,
            count: 1,
            register: Some('a'),
        }]
    );
}

#[test]
fn indent_operators_use_doubled_keys() {
    let mut km = Fixture::default();
    assert_eq!(
        km.run(&[">", ">"]),
        vec![Fixture::op(Operator::Indent, Target::Line(1))]
    );
    assert_eq!(
        km.run(&["3", "<", "<"]),
        vec![Fixture::op(Operator::Outdent, Target::Line(3))]
    );
}

#[test]
fn g_prefixed_case_operators() {
    let mut km = Fixture::default();
    assert_eq!(
        km.run(&["g", "u", "w"]),
        vec![Fixture::op(
            Operator::Lower,
            Target::Motion(Motion::WordNext, 1)
        )]
    );
    assert_eq!(
        km.run(&["g", "U", "U"]),
        vec![Fixture::op(Operator::Upper, Target::Line(1))]
    );
}

#[test]
fn join_replace_and_toggle_case() {
    let mut km = Fixture::default();
    assert_eq!(
        km.run(&["3", "J"]),
        vec![EditCommand::JoinLines {
            count: 3,
            spaces: true
        }]
    );
    assert_eq!(
        km.run(&["g", "J"]),
        vec![EditCommand::JoinLines {
            count: 1,
            spaces: false
        }]
    );
    assert_eq!(
        km.run(&["2", "r", "x"]),
        vec![EditCommand::ReplaceChar { ch: 'x', count: 2 }]
    );
    assert_eq!(
        km.run(&["~"]),
        vec![
            Fixture::op(Operator::ToggleCase, Target::Motion(Motion::Right, 1)),
            EditCommand::Move(Motion::RightBounded)
        ]
    );
}

#[test]
fn shift_d_c_s_and_y_bindings() {
    let mut km = Fixture::default();
    assert_eq!(
        km.run(&["D"]),
        vec![Fixture::op(
            Operator::Delete,
            Target::Motion(Motion::LineEnd, 1)
        )]
    );
    assert_eq!(
        km.run(&["C"]),
        vec![Fixture::op(
            Operator::Change,
            Target::Motion(Motion::LineEnd, 1)
        )]
    );
    let mut km = Fixture::default();
    assert_eq!(
        km.run(&["S"]),
        vec![Fixture::op(Operator::Change, Target::Line(1))]
    );
    let mut km = Fixture::default();
    assert_eq!(
        km.run(&["2", "Y"]),
        vec![Fixture::op(Operator::Yank, Target::Line(2))]
    );
    assert_eq!(
        km.run(&["3", "x"]),
        vec![Fixture::op(
            Operator::Delete,
            Target::Motion(Motion::Right, 3)
        )]
    );
}

#[test]
fn put_carries_a_count_and_direction() {
    let mut km = Fixture::default();
    assert_eq!(
        km.run(&["2", "p"]),
        vec![EditCommand::Put {
            before: false,
            count: 2,
            register: None
        }]
    );
    assert_eq!(
        km.run(&["P"]),
        vec![EditCommand::Put {
            before: true,
            count: 1,
            register: None
        }]
    );
}

#[test]
fn open_line_replaces_the_newline_dance() {
    let mut km = Fixture::default();
    assert_eq!(km.run(&["o"]), vec![EditCommand::OpenLine { above: false }]);
    assert_eq!(km.mode(), EditMode::Insert);
    let mut km = Fixture::default();
    assert_eq!(km.run(&["O"]), vec![EditCommand::OpenLine { above: true }]);
}

#[test]
fn visual_operators_act_on_the_selection() {
    let mut km = Fixture::default();
    assert_eq!(km.run(&["v"]), vec![EditCommand::SetMode(EditMode::Visual)]);
    assert_eq!(
        km.run(&["l"]),
        vec![EditCommand::Select(Motion::RightBounded)]
    );
    assert_eq!(
        km.run(&["y"]),
        vec![
            Fixture::op(Operator::Yank, Target::Selection),
            EditCommand::SetMode(EditMode::Normal)
        ]
    );
    assert_eq!(km.mode(), EditMode::Normal);
}

#[test]
fn visual_motions_take_counts() {
    let mut km = Fixture::default();
    km.run(&["v"]);
    assert_eq!(
        km.run(&["3", "j"]),
        vec![
            EditCommand::Select(Motion::Down),
            EditCommand::Select(Motion::Down),
            EditCommand::Select(Motion::Down)
        ]
    );
}

#[test]
fn visual_indent_and_swap_ends() {
    let mut km = Fixture::default();
    km.run(&["v"]);
    assert_eq!(km.run(&["o"]), vec![EditCommand::SwapSelectionEnds]);
    assert_eq!(
        km.run(&[">"]),
        vec![
            Fixture::op(Operator::Indent, Target::Selection),
            EditCommand::SetMode(EditMode::Normal)
        ]
    );
}

#[test]
fn document_jump_bindings() {
    let mut km = Fixture::default();
    assert_eq!(
        km.run(&["g", "g"]),
        vec![EditCommand::Move(Motion::DocStart)]
    );
    assert_eq!(km.run(&["G"]), vec![EditCommand::Move(Motion::DocEnd)]);
    assert_eq!(
        km.run(&["5", "G"]),
        vec![EditCommand::Move(Motion::GotoLine(4))]
    );
    assert_eq!(
        km.run(&["5", "g", "g"]),
        vec![EditCommand::Move(Motion::GotoLine(4))]
    );
}

#[test]
fn braces_move_by_paragraph() {
    let mut km = Fixture::default();
    assert_eq!(
        km.run(&["{"]),
        vec![EditCommand::Move(Motion::ParagraphPrev)]
    );
    assert_eq!(
        km.run(&["}"]),
        vec![EditCommand::Move(Motion::ParagraphNext)]
    );
}

#[test]
fn fold_and_lsp_bindings() {
    let mut km = Fixture::default();
    assert_eq!(km.run(&["z", "a"]), vec![EditCommand::FoldToggle]);
    assert_eq!(km.run(&["z", "R"]), vec![EditCommand::UnfoldAll]);
    assert_eq!(km.run(&["g", "d"]), vec![EditCommand::GotoDefinition]);
    assert_eq!(km.run(&["g", "r"]), vec![EditCommand::FindReferences]);
    assert_eq!(km.run(&["K"]), vec![EditCommand::Hover]);
}

#[test]
fn function_keys_reach_the_language_server_in_every_mode() {
    let mut km = Fixture::default();
    let f12 = KeyInput {
        key: "F12".into(),
        mods: Mods::default(),
        repeat: false,
    };
    assert_eq!(km.handle(&f12), vec![EditCommand::GotoDefinition]);
    km.handle(&KeyInput {
        key: "i".into(),
        mods: Mods::default(),
        repeat: false,
    });
    assert_eq!(km.handle(&f12), vec![EditCommand::GotoDefinition]);
    let shifted = KeyInput {
        key: "F12".into(),
        mods: Mods {
            shift: true,
            ..Default::default()
        },
        repeat: false,
    };
    assert_eq!(km.handle(&shifted), vec![EditCommand::FindReferences]);
}

#[test]
fn insert_mode_entry_and_escape() {
    let mut km = Fixture::default();
    assert_eq!(km.run(&["i"]), vec![EditCommand::SetMode(EditMode::Insert)]);
    assert_eq!(km.mode(), EditMode::Insert);
    assert_eq!(
        km.run(&["Escape"]),
        vec![
            EditCommand::Move(Motion::LeftBounded),
            EditCommand::SetMode(EditMode::Normal)
        ]
    );
    assert_eq!(km.mode(), EditMode::Normal);
}

#[test]
fn arrow_keys_navigate_in_normal_mode() {
    let mut km = Fixture::default();
    assert_eq!(
        km.run(&["ArrowDown"]),
        vec![EditCommand::Move(Motion::Down)]
    );
}

#[test]
fn ctrl_navigation_never_falls_through_to_vim_commands() {
    let mut km = Fixture::default();
    assert_eq!(
        km.handle(&Fixture::chord("n", Fixture::ctrl())),
        vec![EditCommand::Move(Motion::Down)]
    );
    assert_eq!(
        km.handle(&Fixture::chord("p", Fixture::ctrl())),
        vec![EditCommand::Move(Motion::Up)]
    );
    assert_eq!(km.mode(), EditMode::Normal);
}

#[test]
fn ctrl_e_y_scroll_the_viewport_with_counts() {
    let mut km = Fixture::default();
    km.run(&["3"]);
    assert_eq!(
        km.handle(&Fixture::chord("e", Fixture::ctrl())),
        vec![EditCommand::ScrollViewport(3)]
    );
    assert_eq!(
        km.handle(&Fixture::chord("y", Fixture::ctrl())),
        vec![EditCommand::ScrollViewport(-1)]
    );
}

#[test]
fn ctrl_r_redoes() {
    let mut km = Fixture::default();
    assert_eq!(
        km.handle(&Fixture::chord("r", Fixture::ctrl())),
        vec![EditCommand::Redo]
    );
}

#[test]
fn ctrl_c_escapes_insert_and_visual() {
    let mut km = Fixture::default();
    km.run(&["i"]);
    assert_eq!(
        km.handle(&Fixture::chord("c", Fixture::ctrl())),
        vec![
            EditCommand::Move(Motion::LeftBounded),
            EditCommand::SetMode(EditMode::Normal)
        ]
    );
    km.run(&["v"]);
    assert_eq!(
        km.handle(&Fixture::chord("c", Fixture::ctrl())),
        vec![EditCommand::SetMode(EditMode::Normal)]
    );
    assert_eq!(km.mode(), EditMode::Normal);
}

#[test]
fn colon_hands_the_line_to_the_command_bar() {
    let mut km = Fixture::default();
    assert_eq!(km.run(&[":"]), vec![EditCommand::OpenCommandLine]);
    assert_eq!(
        km.mode(),
        EditMode::Normal,
        "the bar owns the text, so the keymap must not swallow the keys that follow"
    );
    assert_eq!(
        km.run(&["w"]),
        vec![EditCommand::Move(Motion::WordNext)],
        "a key typed after the hand-off is an ordinary normal-mode key again"
    );
}

#[test]
fn slash_and_question_hand_the_search_to_the_find_bar() {
    let mut km = Fixture::default();
    assert_eq!(
        km.run(&["/"]),
        vec![EditCommand::OpenFind { forward: true }]
    );
    assert_eq!(
        km.mode(),
        EditMode::Normal,
        "the bar owns the text, so the keymap must not swallow the keys that follow"
    );
    assert_eq!(
        km.run(&["?"]),
        vec![EditCommand::OpenFind { forward: false }]
    );
}

#[test]
fn pointer_drag_enters_visual_and_click_returns_normal() {
    let mut km = Fixture::default();
    assert_eq!(
        km.pointer_selection_mode(true),
        Some(EditCommand::SetMode(EditMode::Visual))
    );
    assert_eq!(km.mode(), EditMode::Visual);
    assert_eq!(
        km.pointer_selection_mode(false),
        Some(EditCommand::SetMode(EditMode::Normal))
    );
}

#[test]
fn huge_digit_counts_saturate_and_clamp_in_normal_and_visual_modes() {
    let digits = ["9"; 25];

    let mut km = Fixture::default();
    km.run(&digits);
    let moves = km.run(&["j"]);
    assert_eq!(moves.len(), VimInput::MAX_COUNT);
    assert!(
        moves
            .iter()
            .all(|cmd| *cmd == EditCommand::Move(Motion::Down))
    );

    let mut km = Fixture::default();
    km.run(&digits);
    assert_eq!(
        km.run(&["p"]),
        vec![EditCommand::Put {
            before: false,
            count: VimInput::MAX_COUNT,
            register: None,
        }]
    );

    let mut km = Fixture::default();
    km.run(&digits);
    assert_eq!(
        km.run(&["d", "d"]),
        vec![Fixture::op(
            Operator::Delete,
            Target::Line(VimInput::MAX_COUNT),
        )]
    );

    let mut km = Fixture::default();
    km.run(&digits);
    km.run(&["d"]);
    km.run(&digits);
    assert_eq!(
        km.run(&["w"]),
        vec![Fixture::op(
            Operator::Delete,
            Target::Motion(Motion::WordNext, VimInput::MAX_COUNT),
        )]
    );

    let mut km = Fixture::default();
    km.run(&["v"]);
    km.run(&digits);
    let visual_moves = km.run(&["j"]);
    assert_eq!(visual_moves.len(), VimInput::MAX_COUNT);
    assert!(
        visual_moves
            .iter()
            .all(|cmd| *cmd == EditCommand::Select(Motion::Down))
    );
}

#[test]
fn dot_repeat_works_after_missed_multi_key_mapping_prefix() {
    let mut km = Fixture::mapped(&[("n", "jk", "<Esc>")]);
    assert_eq!(
        km.run(&["x"]),
        vec![Fixture::op(
            Operator::Delete,
            Target::Motion(Motion::CharNext, 1),
        )]
    );
    assert_eq!(
        km.run(&["j", "."]),
        vec![
            EditCommand::Move(Motion::Down),
            Fixture::op(Operator::Delete, Target::Motion(Motion::CharNext, 1)),
        ]
    );
}

#[test]
fn dot_repeat_emits_overtype_text_for_replace_mode_changes() {
    let mut km = Fixture::default();
    assert_eq!(
        km.run(&["R"]),
        vec![EditCommand::SetMode(EditMode::Replace)]
    );
    km.record_text("XY");
    km.run(&["Escape"]);
    assert_eq!(km.mode(), EditMode::Normal);

    let replayed = km.run(&["."]);
    assert!(replayed.contains(&EditCommand::OvertypeText("XY".to_string())));
    assert!(!replayed.contains(&EditCommand::InsertText("XY".to_string())));
}
