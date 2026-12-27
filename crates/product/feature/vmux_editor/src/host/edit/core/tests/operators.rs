use super::*;

#[test]
fn an_unset_mark_does_not_move_the_caret() {
    let mut c_fixture = Fixture::new("one\ntwo\n");
    let mut c = c_fixture.core();
    c.mode.value = EditMode::Normal;
    c.set_caret(1);
    c.apply(EditCommand::GotoMark {
        name: 'z',
        linewise: false,
    });
    assert_eq!(c.primary().head, 1);
}

#[test]
fn the_jump_list_walks_back_and_forward() {
    let mut c_fixture = Fixture::new("a\nb\nc\nd\ne\n");
    let mut c = c_fixture.core();
    c.mode.value = EditMode::Normal;
    c.set_caret(0);
    c.apply(EditCommand::Move(Motion::DocEnd));
    let end = c.primary().head;
    c.apply(EditCommand::JumpList {
        back: true,
        count: 1,
    });
    assert_eq!(c.primary().head, 0);
    c.apply(EditCommand::JumpList {
        back: false,
        count: 1,
    });
    assert_eq!(c.primary().head, end);
}

#[test]
fn plain_motions_do_not_record_jumps() {
    let mut c_fixture = Fixture::new("a\nb\nc\n");
    let mut c = c_fixture.core();
    c.mode.value = EditMode::Normal;
    c.set_caret(0);
    c.apply(EditCommand::Move(Motion::Down));
    c.apply(EditCommand::JumpList {
        back: true,
        count: 1,
    });
    assert_eq!(
        {
            let crate::host::edit::buffer::BufferCoords(line, col) =
                crate::host::edit::buffer::BufferCoords::from((&c.buffer, c.primary().head));
            (line, col)
        }
        .0,
        1
    );
}

#[test]
fn the_change_list_revisits_edit_positions() {
    let mut c_fixture = Fixture::new("one\ntwo\nthree\n");
    let mut c = c_fixture.core();
    c.mode.value = EditMode::Normal;
    c.set_caret(0);
    c.apply(EditCommand::ReplaceChar { ch: 'X', count: 1 });
    c.set_caret(
        crate::host::edit::buffer::BufferOffset::from((
            &c.buffer,
            crate::host::edit::buffer::BufferCoords(2, 0),
        ))
        .0,
    );
    c.apply(EditCommand::ReplaceChar { ch: 'Y', count: 1 });
    c.set_caret(
        crate::host::edit::buffer::BufferOffset::from((
            &c.buffer,
            crate::host::edit::buffer::BufferCoords(1, 0),
        ))
        .0,
    );
    c.apply(EditCommand::ChangeList {
        back: true,
        count: 1,
    });
    assert_eq!(
        {
            let crate::host::edit::buffer::BufferCoords(line, col) =
                crate::host::edit::buffer::BufferCoords::from((&c.buffer, c.primary().head));
            (line, col)
        }
        .0,
        0
    );
}

#[test]
fn operator_counts_multiply_the_motion() {
    let mut c_fixture = Fixture::new("one two three four");
    let mut c = c_fixture.core();
    c.set_caret(0);
    c.apply(Fixture::op(
        Operator::Delete,
        Target::Motion(Motion::WordNext, 3),
    ));
    assert_eq!(Fixture::text_of(&c), "four");
}

#[test]
fn inclusive_motion_covers_its_last_character() {
    let mut c_fixture = Fixture::new("foo bar");
    let mut c = c_fixture.core();
    c.set_caret(0);
    c.apply(Fixture::op(
        Operator::Delete,
        Target::Motion(Motion::WordEnd, 1),
    ));
    assert_eq!(Fixture::text_of(&c), " bar");
}

#[test]
fn linewise_motion_deletes_whole_lines() {
    let mut c_fixture = Fixture::new("one\ntwo\nthree\n");
    let mut c = c_fixture.core();
    c.set_caret(
        crate::host::edit::buffer::BufferOffset::from((
            &c.buffer,
            crate::host::edit::buffer::BufferCoords(0, 1),
        ))
        .0,
    );
    c.apply(Fixture::op(
        Operator::Delete,
        Target::Motion(Motion::Down, 1),
    ));
    assert_eq!(Fixture::text_of(&c), "three\n");
}

#[test]
fn exclusive_motion_ending_in_column_one_stops_at_the_previous_line() {
    let mut c_fixture = Fixture::new("foo\nbar\n");
    let mut c = c_fixture.core();
    c.set_caret(1);
    c.apply(Fixture::op(
        Operator::Delete,
        Target::Motion(Motion::WordNext, 1),
    ));
    assert_eq!(Fixture::text_of(&c), "f\nbar\n");
}

#[test]
fn delete_line_yanks_linewise_and_put_opens_a_new_line() {
    let mut c_fixture = Fixture::new("one\ntwo\nthree\n");
    let mut c = c_fixture.core();
    c.mode.value = EditMode::Normal;
    c.set_caret(
        crate::host::edit::buffer::BufferOffset::from((
            &c.buffer,
            crate::host::edit::buffer::BufferCoords(1, 0),
        ))
        .0,
    );
    c.apply(Fixture::op(Operator::Delete, Target::Line(1)));
    assert_eq!(Fixture::text_of(&c), "one\nthree\n");
    assert_eq!(
        crate::edit::register::RegisterLookup::from((&*c.registers, None)).0,
        Some(&RegisterValue::linewise("two\n"))
    );
    c.apply(Fixture::put(false));
    assert_eq!(Fixture::text_of(&c), "one\nthree\ntwo\n");
}

#[test]
fn count_deletes_multiple_lines() {
    let mut c_fixture = Fixture::new("a\nb\nc\nd\n");
    let mut c = c_fixture.core();
    c.mode.value = EditMode::Normal;
    c.set_caret(0);
    c.apply(Fixture::op(Operator::Delete, Target::Line(3)));
    assert_eq!(Fixture::text_of(&c), "d\n");
}

#[test]
fn change_line_keeps_indentation() {
    let mut c_fixture = Fixture::new("    foo\nbar\n");
    let mut c = c_fixture.core();
    c.mode.value = EditMode::Normal;
    c.set_caret(
        crate::host::edit::buffer::BufferOffset::from((
            &c.buffer,
            crate::host::edit::buffer::BufferCoords(0, 4),
        ))
        .0,
    );
    c.apply(Fixture::op(Operator::Change, Target::Line(1)));
    assert_eq!(Fixture::text_of(&c), "    \nbar\n");
    assert_eq!(c.primary().head, 4);
    assert_eq!(c.mode.value, EditMode::Insert);
}

#[test]
fn indent_and_outdent_shift_whole_lines() {
    let mut c_fixture = Fixture::new("a\nb\n");
    let mut c = c_fixture.core();
    c.mode.value = EditMode::Normal;
    c.set_caret(0);
    c.apply(Fixture::op(Operator::Indent, Target::Line(2)));
    assert_eq!(Fixture::text_of(&c), "\ta\n\tb\n");
    c.apply(Fixture::op(Operator::Outdent, Target::Line(2)));
    assert_eq!(Fixture::text_of(&c), "a\nb\n");
}

#[test]
fn case_operators_transform_a_range() {
    let mut c_fixture = Fixture::new("hello");
    let mut c = c_fixture.core();
    c.mode.value = EditMode::Normal;
    c.set_caret(0);
    c.apply(Fixture::op(
        Operator::Upper,
        Target::Motion(Motion::LineEnd, 1),
    ));
    assert_eq!(Fixture::text_of(&c), "HELLO");
    c.apply(Fixture::op(
        Operator::ToggleCase,
        Target::Motion(Motion::LineEnd, 1),
    ));
    assert_eq!(Fixture::text_of(&c), "hello");
}

#[test]
fn line_end_operator_stops_before_the_newline() {
    let mut c_fixture = Fixture::new("abc\ndef\n");
    let mut c = c_fixture.core();
    c.mode.value = EditMode::Normal;
    c.set_caret(2);

    c.apply(Fixture::op(
        Operator::Delete,
        Target::Motion(Motion::LineEnd, 1),
    ));

    assert_eq!(Fixture::text_of(&c), "ab\ndef\n");
}

#[test]
fn replace_char_overwrites_without_entering_insert() {
    let mut c_fixture = Fixture::new("abcd");
    let mut c = c_fixture.core();
    c.mode.value = EditMode::Normal;
    c.set_caret(1);
    c.apply(EditCommand::ReplaceChar { ch: 'X', count: 2 });
    assert_eq!(Fixture::text_of(&c), "aXXd");
    assert_eq!(c.primary().head, 2);
}

#[test]
fn replace_char_past_the_line_end_is_rejected() {
    let mut c_fixture = Fixture::new("ab\ncd\n");
    let mut c = c_fixture.core();
    c.mode.value = EditMode::Normal;
    c.set_caret(1);
    c.apply(EditCommand::ReplaceChar { ch: 'X', count: 4 });
    assert_eq!(Fixture::text_of(&c), "ab\ncd\n");
}

#[test]
fn replace_char_counts_grapheme_clusters_not_scalars() {
    let mut combining = Fixture::new("e\u{0301}b");
    let mut c = combining.core();
    c.mode.value = EditMode::Normal;
    c.set_caret(0);
    c.apply(EditCommand::ReplaceChar { ch: 'x', count: 1 });
    assert_eq!(Fixture::text_of(&c), "xb");
    assert_eq!(c.primary().head, 0);

    let mut zwj = Fixture::new("👨\u{200d}👩\u{200d}👧\u{200d}👦b");
    let mut c = zwj.core();
    c.mode.value = EditMode::Normal;
    c.set_caret(0);
    c.apply(EditCommand::ReplaceChar { ch: 'x', count: 1 });
    assert_eq!(Fixture::text_of(&c), "xb");
    assert_eq!(c.primary().head, 0);

    let mut both = Fixture::new("e\u{0301}👨\u{200d}👩\u{200d}👧\u{200d}👦z");
    let mut c = both.core();
    c.mode.value = EditMode::Normal;
    c.set_caret(0);
    c.apply(EditCommand::ReplaceChar { ch: 'X', count: 2 });
    assert_eq!(Fixture::text_of(&c), "XXz");
    assert_eq!(c.primary().head, 1);
}

#[test]
fn line_span_saturates_huge_counts_without_overflow() {
    let mut c_fixture = Fixture::new("one\ntwo\nthree\n");
    let mut c = c_fixture.core();
    c.mode.value = EditMode::Normal;
    c.set_caret(crate::host::edit::buffer::LineStart::from((&c.buffer, 1)).0);
    c.apply(Fixture::op(Operator::Delete, Target::Line(usize::MAX)));
    assert_eq!(Fixture::text_of(&c), "one\n");
}

#[test]
fn join_lines_collapses_indentation_to_one_space() {
    let mut c_fixture = Fixture::new("foo\n    bar\nbaz\n");
    let mut c = c_fixture.core();
    c.mode.value = EditMode::Normal;
    c.set_caret(0);
    c.apply(EditCommand::JoinLines {
        count: 2,
        spaces: true,
    });
    assert_eq!(Fixture::text_of(&c), "foo bar\nbaz\n");
}

#[test]
fn join_without_spaces_keeps_text_adjacent() {
    let mut c_fixture = Fixture::new("foo\n  bar\n");
    let mut c = c_fixture.core();
    c.mode.value = EditMode::Normal;
    c.set_caret(0);
    c.apply(EditCommand::JoinLines {
        count: 2,
        spaces: false,
    });
    assert_eq!(Fixture::text_of(&c), "foobar\n");
}

#[test]
fn open_line_inherits_indentation() {
    let mut c_fixture = Fixture::new("    foo\n");
    let mut c = c_fixture.core();
    c.mode.value = EditMode::Normal;
    c.set_caret(4);
    c.apply(EditCommand::OpenLine { above: false });
    assert_eq!(Fixture::text_of(&c), "    foo\n    \n");
    assert_eq!(c.mode.value, EditMode::Insert);

    let mut c_fixture = Fixture::new("    foo\n");
    let mut c = c_fixture.core();
    c.mode.value = EditMode::Normal;
    c.set_caret(4);
    c.apply(EditCommand::OpenLine { above: true });
    assert_eq!(Fixture::text_of(&c), "    \n    foo\n");
}

#[test]
fn linewise_put_before_inserts_above_the_current_line() {
    let mut c_fixture = Fixture::new("one\ntwo\n");
    let mut c = c_fixture.core();
    c.mode.value = EditMode::Normal;
    c.registers.slots.insert(
        crate::edit::register::Registers::UNNAMED,
        RegisterValue::linewise("new\n"),
    );
    c.set_caret(
        crate::host::edit::buffer::BufferOffset::from((
            &c.buffer,
            crate::host::edit::buffer::BufferCoords(1, 0),
        ))
        .0,
    );
    c.apply(Fixture::put(true));
    assert_eq!(Fixture::text_of(&c), "one\nnew\ntwo\n");
}

#[test]
fn put_repeats_with_a_count() {
    let mut c_fixture = Fixture::new("a");
    let mut c = c_fixture.core();
    c.mode.value = EditMode::Normal;
    c.registers.slots.insert(
        crate::edit::register::Registers::UNNAMED,
        RegisterValue::charwise("X"),
    );
    c.set_caret(0);
    c.apply(EditCommand::Put {
        before: false,
        count: 3,
        register: None,
    });
    assert_eq!(Fixture::text_of(&c), "aXXX");
}

#[test]
fn named_register_round_trips_through_an_operator() {
    let mut c_fixture = Fixture::new("one\ntwo\n");
    let mut c = c_fixture.core();
    c.mode.value = EditMode::Normal;
    c.set_caret(0);
    c.apply(EditCommand::Op {
        operator: Operator::Yank,
        target: Target::Line(1),
        register: Some('a'),
    });
    c.set_caret(
        crate::host::edit::buffer::BufferOffset::from((
            &c.buffer,
            crate::host::edit::buffer::BufferCoords(1, 0),
        ))
        .0,
    );
    c.apply(EditCommand::Put {
        before: false,
        count: 1,
        register: Some('a'),
    });
    assert_eq!(Fixture::text_of(&c), "one\ntwo\none\n");
}

#[test]
fn cursor_pos_visual_col_for_wide_chars() {
    let mut c_fixture = Fixture::new("あb");
    let mut c = c_fixture.core();
    c.set_caret(1);
    assert_eq!(
        c.cursor_pos(),
        CursorPos {
            line: 0,
            row: 0,
            col: 2,
            char_col: 1
        }
    );
}

#[test]
fn a_cell_column_resolves_to_the_character_the_pointer_landed_on() {
    let mut c_fixture = Fixture::new("今日の予定は？");
    let c = c_fixture.core();

    assert_eq!(c.char_at_cell(0, 0), 0);
    assert_eq!(c.char_at_cell(0, 4), 2);
    assert_eq!(c.char_at_cell(0, 14), 7);
    assert_eq!(c.char_at_cell(0, 99), 7);
}

#[test]
fn typing_over_selection_replaces() {
    let mut c_fixture = Fixture::new("abcdef");
    let mut c = c_fixture.core();
    c.carets.selections = vec![Selection { anchor: 1, head: 4 }];
    c.apply(EditCommand::InsertText("X".into()));
    assert_eq!(Fixture::text_of(&c), "aXef");
}

#[test]
fn undo_redo_roundtrip() {
    let mut c_fixture = Fixture::new("");
    let mut c = c_fixture.core();
    c.apply(EditCommand::InsertText("abc".into()));
    c.apply(EditCommand::SetMode(EditMode::Normal));
    c.apply(EditCommand::InsertText("X".into()));
    c.apply(EditCommand::Undo);
    assert_eq!(Fixture::text_of(&c), "abc");
    c.apply(EditCommand::Undo);
    assert_eq!(Fixture::text_of(&c), "");
    c.apply(EditCommand::Redo);
    assert_eq!(Fixture::text_of(&c), "abc");
}

#[test]
fn typing_run_is_one_undo() {
    let mut c_fixture = Fixture::new("");
    let mut c = c_fixture.core();
    c.apply(EditCommand::InsertText("h".into()));
    c.apply(EditCommand::InsertText("i".into()));
    c.apply(EditCommand::Undo);
    assert_eq!(Fixture::text_of(&c), "");
}

#[test]
fn replace_text_is_one_undoable_edit() {
    let mut c_fixture = Fixture::new("old");
    let mut c = c_fixture.core();
    c.set_caret(2);
    c.apply(EditCommand::ReplaceText("new text".into()));
    assert_eq!(Fixture::text_of(&c), "new text");
    assert_eq!(c.primary().head, 2);
    c.apply(EditCommand::Undo);
    assert_eq!(Fixture::text_of(&c), "old");
}

#[test]
fn replace_text_preserves_caret_in_an_unchanged_body() {
    let old = "---\ntitle: Old\n---\nBody text";
    let new = "---\ntitle: Old\ntags:\n  - note\n---\nBody text";
    let mut c_fixture = Fixture::new(old);
    let mut c = c_fixture.core();
    c.set_caret(old.find("text").unwrap());
    c.apply(EditCommand::ReplaceText(new.into()));
    assert_eq!(c.primary().head, new.find("text").unwrap());
}

#[test]
fn yank_and_paste() {
    let mut c_fixture = Fixture::new("abcdef");
    let mut c = c_fixture.core();
    c.set_caret(0);
    c.mode.value = EditMode::Visual;
    c.apply(EditCommand::Select(Motion::Right));
    c.apply(EditCommand::Select(Motion::Right));
    let out = c.apply(Fixture::op(Operator::Yank, Target::Selection));
    assert_eq!(out.yank, Some(RegisterValue::charwise("abc")));
    c.mode.value = EditMode::Insert;
    c.set_caret(6);
    c.apply(Fixture::put(true));
    assert_eq!(Fixture::text_of(&c), "abcdefabc");
}

#[test]
fn delete_forward_removes_selection() {
    let mut c_fixture = Fixture::new("abcdef");
    let mut c = c_fixture.core();
    c.carets.selections = vec![Selection { anchor: 1, head: 4 }];
    c.apply(EditCommand::DeleteForward);
    assert_eq!(Fixture::text_of(&c), "aef");
}

#[test]
fn undo_back_to_saved_is_clean() {
    let mut c_fixture = Fixture::new("");
    let mut c = c_fixture.core();
    c.apply(EditCommand::InsertText("ab".into()));
    c.mark_saved();
    assert!(!c.revision.dirty);
    c.apply(EditCommand::InsertText("c".into()));
    assert!(c.revision.dirty);
    c.apply(EditCommand::Undo);
    assert_eq!(Fixture::text_of(&c), "ab");
    assert!(!c.revision.dirty, "undo to saved revision clears dirty");
}

#[test]
fn delete_back_is_grapheme_aware() {
    let mut c_fixture = Fixture::new("ae\u{0301}");
    let mut c = c_fixture.core();
    c.set_caret(CharLen::from(&c.buffer.rope).0);
    c.apply(EditCommand::DeleteBack);
    assert_eq!(Fixture::text_of(&c), "a");
}

#[test]
fn paste_after_vs_before_in_normal() {
    let mut c_fixture = Fixture::new("ac");
    let mut c = c_fixture.core();
    c.registers.slots.insert(
        crate::edit::register::Registers::UNNAMED,
        RegisterValue::charwise("X"),
    );
    c.mode.value = EditMode::Normal;
    c.set_caret(0);
    c.apply(Fixture::put(false));
    assert_eq!(Fixture::text_of(&c), "aXc");
    let mut c2_fixture = Fixture::new("ac");
    let mut c2 = c2_fixture.core();
    c2.registers.slots.insert(
        crate::edit::register::Registers::UNNAMED,
        RegisterValue::charwise("X"),
    );
    c2.mode.value = EditMode::Normal;
    c2.set_caret(0);
    c2.apply(Fixture::put(true));
    assert_eq!(Fixture::text_of(&c2), "Xac");
}

#[test]
fn repeated_pastes_undo_one_at_a_time() {
    let mut c_fixture = Fixture::new("a");
    let mut c = c_fixture.core();
    c.registers.slots.insert(
        crate::edit::register::Registers::UNNAMED,
        RegisterValue::charwise("X"),
    );
    c.mode.value = EditMode::Normal;
    c.set_caret(0);
    c.apply(Fixture::put(false));
    c.apply(Fixture::put(false));
    assert_eq!(Fixture::text_of(&c), "aXX");
    c.apply(EditCommand::Undo);
    assert_eq!(Fixture::text_of(&c), "aX");
    c.apply(EditCommand::Undo);
    assert_eq!(Fixture::text_of(&c), "a");
}

#[test]
fn autoscroll_follows_caret_down() {
    let mut c_fixture = Fixture::new("a\nb\nc\nd\ne\nf\n");
    let mut c = c_fixture.core();
    c.viewport.rows = 3;
    c.set_caret(
        crate::host::edit::buffer::BufferOffset::from((
            &c.buffer,
            crate::host::edit::buffer::BufferCoords(5, 0),
        ))
        .0,
    );
    assert_eq!(c.autoscroll(0, 3), Some(3));
}

#[test]
fn down_skips_collapsed_body() {
    let mut c_fixture = Fixture::new("a\nb\nc\nd\ne\n");
    let mut c = c_fixture.core();
    let mut fs = crate::fold::FoldState::default();
    let _ = crate::host::fold::FoldRegionsUpdated::from((
        &mut fs,
        vec![crate::fold::FoldRegion { start: 0, end: 2 }],
    ));
    let _ = crate::host::fold::FoldClosed::from((&mut fs, 0));
    c.viewport.fold_view =
        crate::host::fold::FoldView::from((&fs, LineCount::from(&c.buffer.rope).0 as u32));
    c.set_caret(0);
    c.apply(EditCommand::Move(Motion::Down));
    let (line, _) = {
        let crate::host::edit::buffer::BufferCoords(line, col) =
            crate::host::edit::buffer::BufferCoords::from((&c.buffer, c.primary().head));
        (line, col)
    };
    assert_eq!(line, 3);
}

#[test]
fn vertical_motion_collapses_selection_before_moving() {
    let mut c_fixture = Fixture::new("first\nsecond\nthird\n");
    let mut c = c_fixture.core();
    let start = crate::host::edit::buffer::BufferOffset::from((
        &c.buffer,
        crate::host::edit::buffer::BufferCoords(1, 1),
    ))
    .0;
    let end = crate::host::edit::buffer::BufferOffset::from((
        &c.buffer,
        crate::host::edit::buffer::BufferCoords(2, 3),
    ))
    .0;
    c.carets.selections = vec![Selection {
        anchor: start,
        head: end,
    }];

    c.apply(EditCommand::Move(Motion::Up));

    assert_eq!(c.primary(), Selection::caret(start));
}

#[test]
fn vertical_motion_preserves_column_across_empty_lines() {
    for mode in [EditMode::Insert, EditMode::Normal] {
        let mut c_fixture = Fixture::new("abcdefghij\n\nabcdefghij\n");
        let mut c = c_fixture.core();
        c.viewport.fold_view = crate::host::fold::FoldView::from((
            &crate::fold::FoldState::default(),
            LineCount::from(&c.buffer.rope).0 as u32,
        ));
        c.mode.value = mode;
        c.set_caret(
            crate::host::edit::buffer::BufferOffset::from((
                &c.buffer,
                crate::host::edit::buffer::BufferCoords(0, 5),
            ))
            .0,
        );

        c.apply(EditCommand::Move(Motion::Down));
        assert_eq!(
            {
                let crate::host::edit::buffer::BufferCoords(line, col) =
                    crate::host::edit::buffer::BufferCoords::from((&c.buffer, c.primary().head));
                (line, col)
            },
            (1, 0)
        );

        c.apply(EditCommand::Move(Motion::Down));
        assert_eq!(
            {
                let crate::host::edit::buffer::BufferCoords(line, col) =
                    crate::host::edit::buffer::BufferCoords::from((&c.buffer, c.primary().head));
                (line, col)
            },
            (2, 5)
        );
    }
}
