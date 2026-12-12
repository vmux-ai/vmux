use super::*;

#[test]
fn operators_pair_with_motions_and_doubled_keys() {
    let mut km = Fixture::default();
    assert_eq!(
        km.run(&["d", "w"]),
        vec![Fixture::op(
            Operator::Delete,
            Target::Motion(Motion::WordNext, 1)
        )]
    );
    assert_eq!(
        km.run(&["d", "d"]),
        vec![Fixture::op(Operator::Delete, Target::Line(1))]
    );
    assert_eq!(
        km.run(&["y", "y"]),
        vec![Fixture::op(Operator::Yank, Target::Line(1))]
    );
    assert_eq!(
        km.run(&["c", "c"]),
        vec![Fixture::op(Operator::Change, Target::Line(1))]
    );
    assert_eq!(km.mode(), EditMode::Insert);
}

#[test]
fn counts_multiply_across_operator_and_motion() {
    let mut km = Fixture::default();
    assert_eq!(
        km.run(&["d", "3", "w"]),
        vec![Fixture::op(
            Operator::Delete,
            Target::Motion(Motion::WordNext, 3)
        )]
    );
    assert_eq!(
        km.run(&["2", "d", "3", "w"]),
        vec![Fixture::op(
            Operator::Delete,
            Target::Motion(Motion::WordNext, 6)
        )]
    );
    assert_eq!(
        km.run(&["2", "d", "d"]),
        vec![Fixture::op(Operator::Delete, Target::Line(2))]
    );
}

#[test]
fn operators_take_text_objects() {
    let mut km = Fixture::default();
    assert_eq!(
        km.run(&["d", "i", "w"]),
        vec![Fixture::op(
            Operator::Delete,
            Fixture::object(TextObjectKind::Word, false, 1)
        )]
    );
    assert_eq!(
        km.run(&["c", "a", "\""]),
        vec![Fixture::op(
            Operator::Change,
            Fixture::object(TextObjectKind::DoubleQuote, true, 1)
        )]
    );
    assert_eq!(km.mode(), EditMode::Insert);
}

#[test]
fn text_object_counts_come_from_the_operator() {
    let mut km = Fixture::default();
    assert_eq!(
        km.run(&["2", "d", "i", "("]),
        vec![Fixture::op(
            Operator::Delete,
            Fixture::object(TextObjectKind::Paren, false, 2)
        )]
    );
}

#[test]
fn visual_mode_selects_text_objects() {
    let mut km = Fixture::default();
    km.run(&["v"]);
    assert_eq!(
        km.run(&["i", "p"]),
        vec![EditCommand::SelectTextObject(TextObject {
            kind: TextObjectKind::Paragraph,
            around: false,
            count: 1,
        })]
    );
}

#[test]
fn an_unknown_object_key_abandons_the_operator() {
    let mut km = Fixture::default();
    assert_eq!(km.run(&["d", "i", "z"]), vec![]);
    assert_eq!(
        km.run(&["d", "w"]),
        vec![Fixture::op(
            Operator::Delete,
            Target::Motion(Motion::WordNext, 1)
        )]
    );
}

#[test]
fn find_char_prefixes_consume_the_next_key() {
    let mut km = Fixture::default();
    assert_eq!(
        km.run(&["f", ","]),
        vec![EditCommand::Move(Fixture::find(',', true, false))]
    );
    assert_eq!(
        km.run(&["T", "x"]),
        vec![EditCommand::Move(Fixture::find('x', false, true))]
    );
}

#[test]
fn semicolon_repeats_and_comma_reverses_the_last_find() {
    let mut km = Fixture::default();
    km.run(&["f", "x"]);
    assert_eq!(
        km.run(&[";"]),
        vec![EditCommand::Move(Fixture::find('x', true, false))]
    );
    assert_eq!(
        km.run(&[","]),
        vec![EditCommand::Move(Fixture::find('x', false, false))]
    );
}

#[test]
fn repeat_find_without_a_previous_find_does_nothing() {
    let mut km = Fixture::default();
    assert_eq!(km.run(&[";"]), vec![]);
}

#[test]
fn operators_compose_with_find_char() {
    let mut km = Fixture::default();
    assert_eq!(
        km.run(&["d", "t", ","]),
        vec![Fixture::op(
            Operator::Delete,
            Target::Motion(Fixture::find(',', true, true), 1)
        )]
    );
    assert_eq!(
        km.run(&["2", "d", "f", "x"]),
        vec![Fixture::op(
            Operator::Delete,
            Target::Motion(Fixture::find('x', true, false), 2)
        )]
    );
}

#[test]
fn the_tag_object_is_not_shadowed_by_the_till_prefix() {
    let mut km = Fixture::default();
    assert_eq!(
        km.run(&["d", "i", "t"]),
        vec![Fixture::op(
            Operator::Delete,
            Fixture::object(TextObjectKind::Tag, false, 1)
        )]
    );
}

#[test]
fn word_and_screen_motions_are_bound() {
    let mut km = Fixture::default();
    assert_eq!(km.run(&["W"]), vec![EditCommand::Move(Motion::BigWordNext)]);
    assert_eq!(
        km.run(&["g", "e"]),
        vec![EditCommand::Move(Motion::WordEndPrev)]
    );
    assert_eq!(km.run(&["%"]), vec![EditCommand::Move(Motion::MatchPair)]);
    assert_eq!(km.run(&["H"]), vec![EditCommand::Move(Motion::ScreenTop)]);
    assert_eq!(
        km.run(&["8", "|"]),
        vec![EditCommand::Move(Motion::Column(8))]
    );
}

#[test]
fn visual_g_prefixed_motions_are_not_shadowed() {
    let mut km = Fixture::default();
    km.run(&["v"]);
    assert_eq!(km.mode(), EditMode::Visual);

    assert_eq!(
        km.run(&["g", "e"]),
        vec![EditCommand::Select(Motion::WordEndPrev)]
    );
    assert_eq!(
        km.run(&["g", "E"]),
        vec![EditCommand::Select(Motion::BigWordEndPrev)]
    );
    assert_eq!(
        km.run(&["g", "_"]),
        vec![EditCommand::Select(Motion::LastNonBlank)]
    );
    assert_eq!(km.run(&["e"]), vec![EditCommand::Select(Motion::WordEnd)]);
}

#[test]
fn half_and_full_page_scroll_chords() {
    let mut km = Fixture::default();
    assert_eq!(
        km.handle(&Fixture::chord("d", Fixture::ctrl())),
        vec![EditCommand::Move(Motion::HalfPageDown)]
    );
    assert_eq!(
        km.handle(&Fixture::chord("b", Fixture::ctrl())),
        vec![EditCommand::Move(Motion::PageUp)]
    );
}

#[test]
fn z_prefix_serves_both_folds_and_scroll_placement() {
    let mut km = Fixture::default();
    assert_eq!(km.run(&["z", "a"]), vec![EditCommand::FoldToggle]);
    assert_eq!(
        km.run(&["z", "z"]),
        vec![EditCommand::ScrollCursorTo(ScrollPlacement::Center)]
    );
    assert_eq!(
        km.run(&["z", "b"]),
        vec![EditCommand::ScrollCursorTo(ScrollPlacement::Bottom)]
    );
}

#[test]
fn dot_repeats_the_last_change_not_the_last_motion() {
    let mut km = Fixture::default();
    km.run(&["d", "w"]);
    km.run(&["j", "l"]);
    assert_eq!(
        km.run(&["."]),
        vec![Fixture::op(
            Operator::Delete,
            Target::Motion(Motion::WordNext, 1)
        )]
    );
}

#[test]
fn dot_takes_a_count_and_survives_reuse() {
    let mut km = Fixture::default();
    km.run(&["x"]);
    let expected = Fixture::op(Operator::Delete, Target::Motion(Motion::Right, 1));
    assert_eq!(
        km.run(&["2", "."]),
        vec![expected.clone(), expected.clone()]
    );
    assert_eq!(km.run(&["."]), vec![expected]);
}

#[test]
fn dot_repeats_an_insert_session_including_typed_text() {
    let mut km = Fixture::default();
    km.run(&["i"]);
    km.record_text("hi");
    km.run(&["Escape"]);
    assert_eq!(
        km.run(&["."]),
        vec![
            EditCommand::SetMode(EditMode::Insert),
            EditCommand::InsertText("hi".into()),
            EditCommand::Move(Motion::LeftBounded),
            EditCommand::SetMode(EditMode::Normal),
        ]
    );
}

#[test]
fn a_yank_is_not_a_change() {
    let mut km = Fixture::default();
    km.run(&["x"]);
    km.run(&["y", "y"]);
    assert_eq!(
        km.run(&["."]),
        vec![Fixture::op(
            Operator::Delete,
            Target::Motion(Motion::Right, 1)
        )]
    );
}

#[test]
fn macros_record_and_replay_through_a_register() {
    let mut km = Fixture::default();
    km.run(&["q", "a", "x", "j", "q"]);
    assert_eq!(
        km.run(&["@", "a"]),
        vec![
            Fixture::op(Operator::Delete, Target::Motion(Motion::Right, 1)),
            EditCommand::Move(Motion::Down),
        ]
    );
    assert_eq!(
        km.run(&["@", "@"]),
        vec![
            Fixture::op(Operator::Delete, Target::Motion(Motion::Right, 1)),
            EditCommand::Move(Motion::Down),
        ]
    );
}

#[test]
fn a_counted_macro_replays_repeatedly() {
    let mut km = Fixture::default();
    km.run(&["q", "b", "x", "q"]);
    let once = Fixture::op(Operator::Delete, Target::Motion(Motion::Right, 1));
    assert_eq!(
        km.run(&["3", "@", "b"]),
        vec![once.clone(), once.clone(), once]
    );
}

#[test]
fn replaying_an_empty_register_is_inert() {
    let mut km = Fixture::default();
    assert_eq!(km.run(&["@", "z"]), vec![]);
}

#[test]
fn insert_mode_editing_chords() {
    let mut km = Fixture::default();
    km.run(&["i"]);
    assert_eq!(
        km.handle(&Fixture::chord("w", Fixture::ctrl())),
        vec![EditCommand::DeleteWordBack]
    );
    assert_eq!(
        km.handle(&Fixture::chord("u", Fixture::ctrl())),
        vec![Fixture::op(
            Operator::Delete,
            Target::Motion(Motion::LineStart, 1)
        )]
    );
    assert_eq!(
        km.handle(&Fixture::chord("t", Fixture::ctrl())),
        vec![Fixture::op(Operator::Indent, Target::Line(1))]
    );
    assert_eq!(
        km.handle(&Fixture::chord(" ", Fixture::ctrl())),
        vec![EditCommand::TriggerCompletion]
    );
    assert_eq!(
        km.run(&["Home"]),
        vec![EditCommand::Move(Motion::LineStart)]
    );
    assert_eq!(km.run(&["End"]), vec![EditCommand::Move(Motion::LineEnd)]);
    assert_eq!(km.run(&["PageUp"]), vec![EditCommand::Move(Motion::PageUp)]);
    assert_eq!(
        km.run(&["PageDown"]),
        vec![EditCommand::Move(Motion::PageDown)]
    );
    assert_eq!(km.mode(), EditMode::Insert);
    assert_eq!(
        km.handle(&Fixture::chord("[", Fixture::ctrl())),
        vec![
            EditCommand::Move(Motion::LeftBounded),
            EditCommand::SetMode(EditMode::Normal),
        ]
    );
    assert_eq!(km.mode(), EditMode::Normal);
}

#[test]
fn ctrl_bracket_exits_visual_and_finishes_visual_block_tab_insert() {
    let mut km = Fixture::default();
    km.run(&["v"]);
    assert_eq!(km.mode(), EditMode::Visual);
    assert_eq!(
        km.handle(&Fixture::chord("[", Fixture::ctrl())),
        vec![EditCommand::SetMode(EditMode::Normal)]
    );
    assert_eq!(km.mode(), EditMode::Normal);

    km.handle(&Fixture::chord("v", Fixture::ctrl()));
    assert_eq!(km.mode(), EditMode::VisualBlock);
    km.run(&["I"]);
    assert_eq!(km.mode(), EditMode::Insert);
    assert_eq!(km.run(&["Tab"]), vec![EditCommand::InsertTab]);
    km.record_text("x");
    assert_eq!(
        km.handle(&Fixture::chord("[", Fixture::ctrl())),
        vec![
            EditCommand::FinishBlockInsert {
                text: "\tx".to_string(),
            },
            EditCommand::Move(Motion::LeftBounded),
            EditCommand::SetMode(EditMode::Normal),
        ]
    );
    assert_eq!(km.mode(), EditMode::Normal);
}

#[test]
fn ctrl_r_pastes_a_register_while_inserting() {
    let mut km = Fixture::default();
    km.run(&["i"]);
    assert_eq!(km.handle(&Fixture::chord("r", Fixture::ctrl())), vec![]);
    assert_eq!(
        km.run(&["a"]),
        vec![EditCommand::Put {
            before: true,
            count: 1,
            register: Some('a'),
        }]
    );
}

#[test]
fn jk_maps_to_escape_in_insert_mode() {
    let mut km = Fixture::mapped(&[("i", "jk", "<Esc>")]);
    km.run(&["i"]);
    assert_eq!(km.run(&["j"]), vec![]);
    assert_eq!(
        km.run(&["k"]),
        vec![
            EditCommand::Move(Motion::LeftBounded),
            EditCommand::SetMode(EditMode::Normal),
        ]
    );
    assert_eq!(km.mode(), EditMode::Normal);
}

#[test]
fn an_abandoned_mapping_prefix_replays_as_typed() {
    let mut km = Fixture::mapped(&[("n", "gs", "0")]);
    assert_eq!(km.run(&["g"]), vec![]);
    assert_eq!(
        km.run(&["d"]),
        vec![EditCommand::GotoDefinition],
        "the buffered g and the new d still form gd"
    );
}

#[test]
fn leader_mappings_expand_through_the_configured_leader() {
    let mut km = Fixture::mapped(&[("n", "<leader>s", ":w<CR>")]);
    assert_eq!(km.run(&[" "]), vec![]);
    assert_eq!(km.run(&["s"]), vec![EditCommand::Save]);
}

#[test]
fn an_unmapped_key_is_untouched_by_the_mapping_layer() {
    let mut km = Fixture::mapped(&[("i", "jk", "<Esc>")]);
    assert_eq!(
        km.run(&["x"]),
        vec![Fixture::op(
            Operator::Delete,
            Target::Motion(Motion::Right, 1)
        )]
    );
}

#[test]
fn ctrl_v_toggles_visual_block() {
    let mut km = Fixture::default();
    assert_eq!(
        km.handle(&Fixture::chord("v", Fixture::ctrl())),
        vec![EditCommand::SetMode(EditMode::VisualBlock)]
    );
    assert_eq!(km.mode(), EditMode::VisualBlock);
    assert_eq!(
        km.handle(&Fixture::chord("v", Fixture::ctrl())),
        vec![EditCommand::SetMode(EditMode::Normal)]
    );
}

#[test]
fn block_insert_starts_then_replicates_on_escape() {
    let mut km = Fixture::default();
    km.handle(&Fixture::chord("v", Fixture::ctrl()));
    assert_eq!(
        km.run(&["I"]),
        vec![EditCommand::BeginBlockInsert { after: false }]
    );
    assert_eq!(km.mode(), EditMode::Insert);
    km.record_text("xy");
    assert_eq!(
        km.run(&["Escape"]),
        vec![
            EditCommand::FinishBlockInsert { text: "xy".into() },
            EditCommand::Move(Motion::LeftBounded),
            EditCommand::SetMode(EditMode::Normal),
        ]
    );
}

#[test]
fn block_operators_route_through_the_selection() {
    let mut km = Fixture::default();
    km.handle(&Fixture::chord("v", Fixture::ctrl()));
    assert_eq!(
        km.run(&["d"]),
        vec![
            Fixture::op(Operator::Delete, Target::Selection),
            EditCommand::SetMode(EditMode::Normal)
        ]
    );
}
