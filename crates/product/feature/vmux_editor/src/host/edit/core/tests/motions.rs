use super::*;

#[test]
fn counted_find_reaches_the_nth_match() {
    let mut c_fixture = Fixture::new("a,b,c,d");
    let mut c = c_fixture.core();
    c.mode.value = EditMode::Normal;
    c.set_caret(0);
    c.apply(Fixture::op(
        Operator::Delete,
        Target::Motion(
            Motion::FindChar {
                ch: ',',
                forward: true,
                till: false,
            },
            2,
        ),
    ));
    assert_eq!(Fixture::text_of(&c), "c,d");
}

#[test]
fn match_pair_jumps_both_directions() {
    let mut c_fixture = Fixture::new("foo(bar[baz])");
    let mut c = c_fixture.core();
    c.mode.value = EditMode::Normal;
    c.set_caret(0);
    c.apply(EditCommand::Move(Motion::MatchPair));
    assert_eq!(c.primary().head, 12);
    c.apply(EditCommand::Move(Motion::MatchPair));
    assert_eq!(c.primary().head, 3);
}

#[test]
fn big_word_motions_span_punctuation() {
    let mut c_fixture = Fixture::new("foo.bar baz");
    let mut c = c_fixture.core();
    c.mode.value = EditMode::Normal;
    c.set_caret(0);
    c.apply(EditCommand::Move(Motion::BigWordNext));
    assert_eq!(c.primary().head, 8);
    c.apply(EditCommand::Move(Motion::BigWordPrev));
    assert_eq!(c.primary().head, 0);
    c.apply(EditCommand::Move(Motion::BigWordEnd));
    assert_eq!(c.primary().head, 6);
}

#[test]
fn word_end_prev_walks_back_to_the_previous_word() {
    let mut c_fixture = Fixture::new("one two three");
    let mut c = c_fixture.core();
    c.mode.value = EditMode::Normal;
    c.set_caret(8);
    c.apply(EditCommand::Move(Motion::WordEndPrev));
    assert_eq!(c.primary().head, 6);
}

#[test]
fn screen_motions_use_the_viewport_top() {
    let mut c_fixture = Fixture::new("a\nb\nc\nd\ne\nf\ng\n");
    let mut c = c_fixture.core();
    c.mode.value = EditMode::Normal;
    c.viewport.rows = 4;
    c.viewport.top_row = 2;
    c.apply(EditCommand::Move(Motion::ScreenTop));
    assert_eq!(
        {
            let crate::host::edit::buffer::BufferCoords(line, col) =
                crate::host::edit::buffer::BufferCoords::from((&c.buffer, c.primary().head));
            (line, col)
        }
        .0,
        2
    );
    c.apply(EditCommand::Move(Motion::ScreenBottom));
    assert_eq!(
        {
            let crate::host::edit::buffer::BufferCoords(line, col) =
                crate::host::edit::buffer::BufferCoords::from((&c.buffer, c.primary().head));
            (line, col)
        }
        .0,
        5
    );
    c.apply(EditCommand::Move(Motion::ScreenMiddle));
    assert_eq!(
        {
            let crate::host::edit::buffer::BufferCoords(line, col) =
                crate::host::edit::buffer::BufferCoords::from((&c.buffer, c.primary().head));
            (line, col)
        }
        .0,
        3
    );
}

#[test]
fn screen_motions_account_for_collapsed_folds_above_top_row() {
    let mut c_fixture = Fixture::new("l0\nl1\nl2\nl3\nl4\nl5\nl6\nl7\nl8\nl9\nl10\nl11\n");
    let mut c = c_fixture.core();
    c.mode.value = EditMode::Normal;
    let mut folds = crate::fold::FoldState::default();
    let _ = crate::host::fold::FoldRegionsUpdated::from((
        &mut folds,
        vec![
            crate::fold::FoldRegion { start: 1, end: 4 },
            crate::fold::FoldRegion { start: 6, end: 8 },
        ],
    ));
    let _ = crate::host::fold::FoldClosed::from((&mut folds, 1));
    let _ = crate::host::fold::FoldClosed::from((&mut folds, 6));
    c.viewport.fold_view =
        crate::host::fold::FoldView::from((&folds, LineCount::from(&c.buffer.rope).0 as u32));
    c.viewport.rows = 4;
    c.viewport.top_row = 2;

    c.apply(EditCommand::Move(Motion::ScreenTop));
    assert_eq!(
        {
            let crate::host::edit::buffer::BufferCoords(line, col) =
                crate::host::edit::buffer::BufferCoords::from((&c.buffer, c.primary().head));
            (line, col)
        }
        .0,
        5
    );
    c.apply(EditCommand::Move(Motion::ScreenMiddle));
    assert_eq!(
        {
            let crate::host::edit::buffer::BufferCoords(line, col) =
                crate::host::edit::buffer::BufferCoords::from((&c.buffer, c.primary().head));
            (line, col)
        }
        .0,
        6
    );
    c.apply(EditCommand::Move(Motion::ScreenBottom));
    assert_eq!(
        {
            let crate::host::edit::buffer::BufferCoords(line, col) =
                crate::host::edit::buffer::BufferCoords::from((&c.buffer, c.primary().head));
            (line, col)
        }
        .0,
        10
    );
}

#[test]
fn column_motion_is_one_based() {
    let mut c_fixture = Fixture::new("abcdef");
    let mut c = c_fixture.core();
    c.mode.value = EditMode::Normal;
    c.set_caret(0);
    c.apply(EditCommand::Move(Motion::Column(4)));
    assert_eq!(c.primary().head, 3);
}

#[test]
fn a_new_edit_after_undo_branches_and_time_travel_reaches_the_old_one() {
    let mut c_fixture = Fixture::new("");
    let mut c = c_fixture.core();
    c.apply(EditCommand::InsertText("first".into()));
    c.apply(EditCommand::Undo);
    assert_eq!(Fixture::text_of(&c), "");
    c.apply(EditCommand::InsertText("second".into()));
    assert_eq!(Fixture::text_of(&c), "second");

    c.apply(EditCommand::UndoTime {
        forward: false,
        count: 1,
    });
    assert_eq!(
        Fixture::text_of(&c),
        "first",
        "g- reaches the abandoned branch"
    );
    c.apply(EditCommand::UndoTime {
        forward: true,
        count: 1,
    });
    assert_eq!(Fixture::text_of(&c), "second");
}

#[test]
fn bounded_horizontal_motion_stops_at_a_hard_wrap() {
    let mut c_fixture = Fixture::new("alpha\nbeta\n");
    let mut c = c_fixture.core();
    c.mode.value = EditMode::Normal;
    c.set_caret(
        crate::host::edit::buffer::BufferOffset::from((
            &c.buffer,
            crate::host::edit::buffer::BufferCoords(0, 4),
        ))
        .0,
    );
    c.apply(EditCommand::Move(Motion::RightBounded));
    assert_eq!(
        {
            let crate::host::edit::buffer::BufferCoords(line, col) =
                crate::host::edit::buffer::BufferCoords::from((&c.buffer, c.primary().head));
            (line, col)
        },
        (0, 4)
    );
    c.set_caret(
        crate::host::edit::buffer::BufferOffset::from((
            &c.buffer,
            crate::host::edit::buffer::BufferCoords(1, 0),
        ))
        .0,
    );
    c.apply(EditCommand::Move(Motion::LeftBounded));
    assert_eq!(
        {
            let crate::host::edit::buffer::BufferCoords(line, col) =
                crate::host::edit::buffer::BufferCoords::from((&c.buffer, c.primary().head));
            (line, col)
        },
        (1, 0)
    );
}

#[test]
fn increment_finds_the_number_at_or_after_the_caret() {
    let mut c_fixture = Fixture::new("item 41 done");
    let mut c = c_fixture.core();
    c.mode.value = EditMode::Normal;
    c.set_caret(0);
    c.apply(EditCommand::Increment(1));
    assert_eq!(Fixture::text_of(&c), "item 42 done");
}

#[test]
fn increment_crosses_zero_on_a_negative_number() {
    let mut c_fixture = Fixture::new("x -1 y");
    let mut c = c_fixture.core();
    c.mode.value = EditMode::Normal;
    c.set_caret(0);
    c.apply(EditCommand::Increment(2));
    assert_eq!(Fixture::text_of(&c), "x 1 y");
}

#[test]
fn increment_preserves_zero_padding() {
    let mut c_fixture = Fixture::new("v007");
    let mut c = c_fixture.core();
    c.mode.value = EditMode::Normal;
    c.set_caret(0);
    c.apply(EditCommand::Increment(1));
    assert_eq!(Fixture::text_of(&c), "v008");
}

#[test]
fn increment_without_a_number_is_inert() {
    let mut c_fixture = Fixture::new("no digits");
    let mut c = c_fixture.core();
    c.mode.value = EditMode::Normal;
    c.set_caret(0);
    c.apply(EditCommand::Increment(1));
    assert_eq!(Fixture::text_of(&c), "no digits");
}

#[test]
fn block_delete_removes_a_rectangle() {
    let mut c_fixture = Fixture::block("abcd\nefgh\nijkl\n", (0, 1), (2, 2));
    let mut c = c_fixture.core();
    c.apply(Fixture::op(Operator::Delete, Target::Selection));
    assert_eq!(Fixture::text_of(&c), "ad\neh\nil\n");
    assert_eq!(c.mode.value, EditMode::Normal);
}

#[test]
fn block_yank_joins_rows_with_newlines() {
    let mut c_fixture = Fixture::block("abcd\nefgh\n", (0, 1), (1, 2));
    let mut c = c_fixture.core();
    let out = c.apply(Fixture::op(Operator::Yank, Target::Selection));
    assert_eq!(
        out.yank,
        Some(RegisterValue {
            text: "bc\nfg".into(),
            kind: RegisterKind::Blockwise,
        })
    );
}

#[test]
fn block_rows_clamp_to_short_lines() {
    let mut c_fixture = Fixture::block("abcd\nx\nijkl\n", (0, 1), (2, 2));
    let c = c_fixture.core();
    let rows = c.block_rows();
    assert_eq!(rows.len(), 3);
    assert!(rows[1].is_empty(), "the short line contributes no columns");
}

#[test]
fn block_put_inserts_a_column_on_each_line() {
    let mut c_fixture = Fixture::new("ab\ncd\n");
    let mut c = c_fixture.core();
    c.mode.value = EditMode::Normal;
    c.registers.slots.insert(
        crate::edit::register::Registers::UNNAMED,
        RegisterValue {
            text: "X\nY".into(),
            kind: RegisterKind::Blockwise,
        },
    );
    c.set_caret(0);
    c.apply(Fixture::put(true));
    assert_eq!(Fixture::text_of(&c), "Xab\nYcd\n");
}

#[test]
fn block_put_pads_short_lines_out_to_the_column() {
    let mut c_fixture = Fixture::new("abcd\nx\n");
    let mut c = c_fixture.core();
    c.mode.value = EditMode::Normal;
    c.registers.slots.insert(
        crate::edit::register::Registers::UNNAMED,
        RegisterValue {
            text: "1\n2".into(),
            kind: RegisterKind::Blockwise,
        },
    );
    c.set_caret(
        crate::host::edit::buffer::BufferOffset::from((
            &c.buffer,
            crate::host::edit::buffer::BufferCoords(0, 3),
        ))
        .0,
    );
    c.apply(Fixture::put(true));
    assert_eq!(Fixture::text_of(&c), "abc1d\nx  2\n");
}

#[test]
fn block_case_operator_covers_every_row() {
    let mut c_fixture = Fixture::block("abcd\nefgh\n", (0, 0), (1, 1));
    let mut c = c_fixture.core();
    c.apply(Fixture::op(Operator::Upper, Target::Selection));
    assert_eq!(Fixture::text_of(&c), "ABcd\nEFgh\n");
}

#[test]
fn block_insert_replicates_typed_text_down_the_column() {
    let mut c_fixture = Fixture::block("abc\ndef\nghi\n", (0, 1), (2, 1));
    let mut c = c_fixture.core();
    c.apply(EditCommand::BeginBlockInsert { after: false });
    assert_eq!(c.mode.value, EditMode::Insert);
    c.apply(EditCommand::InsertText("-".into()));
    c.apply(EditCommand::FinishBlockInsert { text: "-".into() });
    assert_eq!(Fixture::text_of(&c), "a-bc\nd-ef\ng-hi\n");
}

#[test]
fn block_append_inserts_after_the_right_edge() {
    let mut c_fixture = Fixture::block("abc\ndef\n", (0, 0), (1, 0));
    let mut c = c_fixture.core();
    c.apply(EditCommand::BeginBlockInsert { after: true });
    c.apply(EditCommand::InsertText("!".into()));
    c.apply(EditCommand::FinishBlockInsert { text: "!".into() });
    assert_eq!(Fixture::text_of(&c), "a!bc\nd!ef\n");
}

#[test]
fn block_selection_renders_one_span_per_row() {
    let mut c_fixture = Fixture::block("abcd\nefgh\n", (0, 1), (1, 2));
    let c = c_fixture.core();
    let spans = c.sel_spans(0, 4);
    assert_eq!(spans.len(), 2);
    assert!(spans.iter().all(|s| s.start == 1 && s.end == 3));
}

#[test]
fn overtype_replaces_characters_and_backspace_restores_them() {
    let mut c_fixture = Fixture::new("abcd");
    let mut c = c_fixture.core();
    c.mode.value = EditMode::Replace;
    c.set_caret(0);
    c.apply(EditCommand::OvertypeText("XY".into()));
    assert_eq!(Fixture::text_of(&c), "XYcd");
    c.apply(EditCommand::DeleteBack);
    assert_eq!(Fixture::text_of(&c), "Xbcd");
    c.apply(EditCommand::DeleteBack);
    assert_eq!(Fixture::text_of(&c), "abcd");
}

#[test]
fn overtype_past_the_line_end_appends() {
    let mut c_fixture = Fixture::new("ab\ncd\n");
    let mut c = c_fixture.core();
    c.mode.value = EditMode::Replace;
    c.set_caret(2);
    c.apply(EditCommand::OvertypeText("XY".into()));
    assert_eq!(Fixture::text_of(&c), "abXY\ncd\n");
}

#[test]
fn substitute_replaces_the_first_match_per_line_without_g() {
    let mut c_fixture = Fixture::new("aa bb aa\naa cc\n");
    let mut c = c_fixture.core();
    c.mode.value = EditMode::Normal;
    c.apply(EditCommand::Substitute {
        range: ExRange::WholeFile,
        pattern: "aa".into(),
        replacement: "X".into(),
        all: false,
    });
    assert_eq!(Fixture::text_of(&c), "X bb aa\nX cc\n");
}

#[test]
fn substitute_with_g_replaces_every_match() {
    let mut c_fixture = Fixture::new("aa bb aa\n");
    let mut c = c_fixture.core();
    c.mode.value = EditMode::Normal;
    c.apply(EditCommand::Substitute {
        range: ExRange::WholeFile,
        pattern: "aa".into(),
        replacement: "X".into(),
        all: true,
    });
    assert_eq!(Fixture::text_of(&c), "X bb X\n");
}

#[test]
fn substitute_honours_a_line_range() {
    let mut c_fixture = Fixture::new("a\na\na\n");
    let mut c = c_fixture.core();
    c.mode.value = EditMode::Normal;
    c.apply(EditCommand::Substitute {
        range: ExRange::Lines(1, 1),
        pattern: "a".into(),
        replacement: "b".into(),
        all: false,
    });
    assert_eq!(Fixture::text_of(&c), "a\nb\na\n");
}

#[test]
fn substitute_expands_ampersand_to_the_match() {
    let mut c_fixture = Fixture::new("cat\n");
    let mut c = c_fixture.core();
    c.mode.value = EditMode::Normal;
    c.apply(EditCommand::Substitute {
        range: ExRange::WholeFile,
        pattern: "cat".into(),
        replacement: "[&]".into(),
        all: false,
    });
    assert_eq!(Fixture::text_of(&c), "[cat]\n");
}

#[test]
fn reshape_rewrites_the_indentation_as_one_undoable_edit() {
    let mut c_fixture = Fixture::new("fn a() {\n\tb();\n\t\tc();\n}\n");
    let mut c = c_fixture.core();
    c.mode.value = EditMode::Normal;

    c.apply(EditCommand::Reshape(crate::shape::BufferShape {
        indent: vmux_contract::event::FileIndent {
            spaces: true,
            width: 2,
        },
        line_ending: vmux_contract::event::FileLineEnding::Lf,
    }));

    assert_eq!(Fixture::text_of(&c), "fn a() {\n  b();\n    c();\n}\n");
    assert!(c.revision.dirty);
    c.apply(EditCommand::Undo);
    assert_eq!(Fixture::text_of(&c), "fn a() {\n\tb();\n\t\tc();\n}\n");
}

#[test]
fn reshaping_to_the_current_shape_leaves_the_buffer_unchanged() {
    let mut c_fixture = Fixture::new("a\n  b\n");
    let mut c = c_fixture.core();
    c.mode.value = EditMode::Normal;

    c.apply(EditCommand::Reshape(crate::shape::BufferShape {
        indent: vmux_contract::event::FileIndent {
            spaces: true,
            width: 2,
        },
        line_ending: vmux_contract::event::FileLineEnding::Lf,
    }));

    assert_eq!(Fixture::text_of(&c), "a\n  b\n");
    assert!(!c.revision.dirty);
}

#[test]
fn ex_delete_removes_lines_and_yanks_them_linewise() {
    let mut c_fixture = Fixture::new("one\ntwo\nthree\n");
    let mut c = c_fixture.core();
    c.mode.value = EditMode::Normal;
    c.apply(EditCommand::ExDelete(ExRange::Lines(0, 1)));
    assert_eq!(Fixture::text_of(&c), "three\n");
    assert_eq!(
        crate::edit::register::RegisterLookup::from((&*c.registers, None)).0,
        Some(&RegisterValue::linewise("one\ntwo\n"))
    );
}

#[test]
fn search_jumps_to_the_next_match_and_wraps() {
    let mut c_fixture = Fixture::new("alpha beta alpha gamma");
    let mut c = c_fixture.core();
    c.mode.value = EditMode::Normal;
    c.set_caret(0);
    c.apply(EditCommand::SetSearch {
        pattern: "alpha".into(),
        forward: true,
    });
    assert_eq!(c.primary().head, 11);
    c.apply(EditCommand::Move(Motion::SearchNext { reverse: false }));
    assert_eq!(c.primary().head, 0);
    c.apply(EditCommand::Move(Motion::SearchNext { reverse: true }));
    assert_eq!(c.primary().head, 11);
}

#[test]
fn a_backward_search_reverses_what_n_means() {
    let mut c_fixture = Fixture::new("x a x a x");
    let mut c = c_fixture.core();
    c.mode.value = EditMode::Normal;
    c.set_caret(4);
    c.apply(EditCommand::SetSearch {
        pattern: "x".into(),
        forward: false,
    });
    assert_eq!(c.primary().head, 0);
    c.apply(EditCommand::Move(Motion::SearchNext { reverse: false }));
    assert_eq!(c.primary().head, 8);
}

#[test]
fn star_searches_the_whole_word_under_the_cursor() {
    let mut c_fixture = Fixture::new("cat category cat");
    let mut c = c_fixture.core();
    c.mode.value = EditMode::Normal;
    c.set_caret(0);
    c.apply(EditCommand::SearchWord { forward: true });
    assert_eq!(c.primary().head, 13);
}

#[test]
fn search_composes_with_an_operator() {
    let mut c_fixture = Fixture::new("one two three");
    let mut c = c_fixture.core();
    c.mode.value = EditMode::Normal;
    c.set_caret(0);
    c.apply(EditCommand::SetSearch {
        pattern: "three".into(),
        forward: true,
    });
    c.set_caret(0);
    c.apply(Fixture::op(
        Operator::Delete,
        Target::Motion(Motion::SearchNext { reverse: false }, 1),
    ));
    assert_eq!(Fixture::text_of(&c), "three");
}

#[test]
fn an_invalid_pattern_leaves_the_caret_alone() {
    let mut c_fixture = Fixture::new("abc");
    let mut c = c_fixture.core();
    c.mode.value = EditMode::Normal;
    c.set_caret(1);
    c.apply(EditCommand::SetSearch {
        pattern: "\\v(".into(),
        forward: true,
    });
    assert_eq!(c.primary().head, 1);
    assert!(c.search.query.is_none());
}

#[test]
fn highlight_spans_appear_only_while_highlighting_is_on() {
    let mut c_fixture = Fixture::new("foo bar foo\n");
    let mut c = c_fixture.core();
    c.mode.value = EditMode::Normal;
    c.apply(EditCommand::SetSearch {
        pattern: "foo".into(),
        forward: true,
    });
    assert_eq!(c.search_spans(&c.search_matches(), 0, 4).len(), 2);
    c.apply(EditCommand::ClearSearchHighlight);
    assert!(c.search_spans(&c.search_matches(), 0, 4).is_empty());
}

#[test]
fn marks_return_to_a_saved_position() {
    let mut c_fixture = Fixture::new("one\ntwo\nthree\n");
    let mut c = c_fixture.core();
    c.mode.value = EditMode::Normal;
    c.set_caret(
        crate::host::edit::buffer::BufferOffset::from((
            &c.buffer,
            crate::host::edit::buffer::BufferCoords(1, 1),
        ))
        .0,
    );
    c.apply(EditCommand::SetMark('a'));
    c.set_caret(0);
    c.apply(EditCommand::GotoMark {
        name: 'a',
        linewise: false,
    });
    assert_eq!(
        {
            let crate::host::edit::buffer::BufferCoords(line, col) =
                crate::host::edit::buffer::BufferCoords::from((&c.buffer, c.primary().head));
            (line, col)
        },
        (1, 1)
    );
}

#[test]
fn a_linewise_mark_lands_on_the_first_non_blank() {
    let mut c_fixture = Fixture::new("one\n    two\n");
    let mut c = c_fixture.core();
    c.mode.value = EditMode::Normal;
    c.set_caret(
        crate::host::edit::buffer::BufferOffset::from((
            &c.buffer,
            crate::host::edit::buffer::BufferCoords(1, 7),
        ))
        .0,
    );
    c.apply(EditCommand::SetMark('b'));
    c.set_caret(0);
    c.apply(EditCommand::GotoMark {
        name: 'b',
        linewise: true,
    });
    assert_eq!(
        {
            let crate::host::edit::buffer::BufferCoords(line, col) =
                crate::host::edit::buffer::BufferCoords::from((&c.buffer, c.primary().head));
            (line, col)
        },
        (1, 4)
    );
}

#[test]
fn marks_slide_when_text_is_inserted_before_them() {
    let mut c_fixture = Fixture::new("one\ntwo\n");
    let mut c = c_fixture.core();
    c.mode.value = EditMode::Normal;
    c.set_caret(
        crate::host::edit::buffer::BufferOffset::from((
            &c.buffer,
            crate::host::edit::buffer::BufferCoords(1, 0),
        ))
        .0,
    );
    c.apply(EditCommand::SetMark('a'));
    c.set_caret(0);
    c.apply(EditCommand::OpenLine { above: true });
    c.apply(EditCommand::InsertText("zero".into()));
    c.apply(EditCommand::SetMode(EditMode::Normal));
    c.apply(EditCommand::GotoMark {
        name: 'a',
        linewise: false,
    });
    assert_eq!(
        {
            let crate::host::edit::buffer::BufferCoords(line, col) =
                crate::host::edit::buffer::BufferCoords::from((&c.buffer, c.primary().head));
            (line, col)
        },
        (2, 0)
    );
}
