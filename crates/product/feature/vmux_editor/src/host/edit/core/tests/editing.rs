use super::*;

#[test]
fn append_at_line_end_types_past_the_last_character() {
    assert_eq!(
        Fixture::typed_after_vim_keys("ab\n", 0, &["A"], "X"),
        "abX\n"
    );
}

#[test]
fn append_on_the_last_character_types_past_it() {
    assert_eq!(
        Fixture::typed_after_vim_keys("ab\n", 1, &["a"], "X"),
        "abX\n"
    );
}

#[test]
fn cached_search_matches_follow_an_edit_and_a_new_pattern() {
    let mut c_fixture = Fixture::new("foo bar foo\n");
    let mut c = c_fixture.core();
    c.mode.value = EditMode::Normal;
    let count = |c: &mut EditCoreItem<'_, '_>| {
        c.refresh_search_matches();
        c.cached_search_matches().len()
    };

    c.apply(EditCommand::SetSearch {
        pattern: "foo".into(),
        forward: true,
    });
    assert_eq!(count(&mut c), 2);

    c.mode.value = EditMode::Insert;
    c.set_caret(0);
    c.apply(EditCommand::InsertText("foo ".into()));
    assert_eq!(count(&mut c), 3, "an edit must not serve a stale match set");

    c.apply(EditCommand::SetSearch {
        pattern: "bar".into(),
        forward: true,
    });
    assert_eq!(
        count(&mut c),
        1,
        "a new pattern must not serve the old one's matches"
    );
}

#[test]
fn cached_search_matches_survive_an_undo_onto_a_different_edit() {
    let mut c_fixture = Fixture::new("foo\n");
    let mut c = c_fixture.core();
    c.mode.value = EditMode::Insert;
    c.apply(EditCommand::SetSearch {
        pattern: "foo".into(),
        forward: true,
    });
    c.set_caret(3);
    c.apply(EditCommand::InsertText(" foo".into()));
    c.refresh_search_matches();
    assert_eq!(c.cached_search_matches().len(), 2);

    c.apply(EditCommand::Undo);
    c.set_caret(3);
    c.apply(EditCommand::InsertText(" foo foo".into()));
    c.refresh_search_matches();

    assert_eq!(
        c.cached_search_matches().len(),
        3,
        "a revision number is reused across undo branches, so it cannot key the cache alone"
    );
}

#[test]
fn only_a_selection_highlights_its_other_occurrences() {
    let mut c_fixture = Fixture::new("id\nid_x\nother\nid\nid\n");
    let mut c = c_fixture.core();
    c.mode.value = EditMode::Normal;
    c.set_caret(0);
    assert!(
        c.word_highlight_spans(0, 5).is_empty(),
        "a bare caret sitting on a word must not light up the whole file"
    );

    c.set_active(Selection { anchor: 0, head: 2 });
    let in_band = |first, rows| {
        c.word_highlight_spans(first, rows)
            .iter()
            .map(|s| (s.line, s.start, s.end))
            .collect::<Vec<_>>()
    };

    assert_eq!(in_band(0, 3), vec![(0, 0, 2), (1, 0, 2)]);
    assert_eq!(
        in_band(0, 5),
        vec![(0, 0, 2), (1, 0, 2), (3, 0, 2), (4, 0, 2)]
    );
    assert_eq!(in_band(3, 2), vec![(3, 0, 2), (4, 0, 2)]);
}

#[test]
fn pasting_types_after_the_pasted_text() {
    let mut c_fixture = Fixture::new("ab\n");
    let mut c = c_fixture.core();
    c.mode.value = EditMode::Insert;
    c.set_caret(2);
    c.paste("XY");
    c.apply(EditCommand::InsertText("Z".into()));

    assert_eq!(Fixture::text_of(&c), "abXYZ\n");
}

#[test]
fn pasting_replaces_the_selection() {
    let mut c_fixture = Fixture::new("abcd\n");
    let mut c = c_fixture.core();
    c.mode.value = EditMode::Insert;
    c.carets.selections = vec![Selection { anchor: 1, head: 3 }];
    c.paste("X");

    assert_eq!(Fixture::text_of(&c), "aXd\n");
}

#[test]
fn undo_takes_a_paste_back_on_its_own() {
    let mut c_fixture = Fixture::new("");
    let mut c = c_fixture.core();
    c.mode.value = EditMode::Insert;
    c.apply(EditCommand::InsertText("a".into()));
    c.paste("XY");
    c.apply(EditCommand::InsertText("b".into()));

    c.apply(EditCommand::Undo);
    assert_eq!(Fixture::text_of(&c), "aXY");
    c.apply(EditCommand::Undo);
    assert_eq!(Fixture::text_of(&c), "a");
}

#[test]
fn putting_in_normal_mode_lands_on_the_last_pasted_character() {
    let mut c_fixture = Fixture::new("ab\n");
    let mut c = c_fixture.core();
    c.mode.value = EditMode::Normal;
    c.registers.slots.insert(
        crate::edit::register::Registers::UNNAMED,
        RegisterValue::charwise("XY"),
    );
    c.set_caret(0);
    c.apply(Fixture::put(false));

    assert_eq!(Fixture::text_of(&c), "aXYb\n");
    assert_eq!(c.primary().head, 2);
}

#[test]
fn selecting_all_occurrences_skips_the_ones_inside_longer_words() {
    let mut c_fixture = Fixture::new("id width id_x\nid\n");
    let mut c = c_fixture.core();
    c.apply(EditCommand::SelectAllOccurrences);

    let hits: Vec<&str> = c
        .carets
        .selections
        .iter()
        .map(|s| {
            let text = c.buffer.rope.to_string();
            let chars: Vec<char> = text.chars().collect();
            let r = s.range();
            chars[r.start..r.end].iter().collect::<String>()
        })
        .map(|s| Box::leak(s.into_boxed_str()) as &str)
        .collect();
    assert_eq!(hits, vec!["id", "id"], "`width` and `id_x` are other words");
}

#[test]
fn selecting_all_occurrences_off_a_word_leaves_the_carets_alone() {
    let mut c_fixture = Fixture::new("id  id\n");
    let mut c = c_fixture.core();
    c.carets.selections = vec![Selection { anchor: 3, head: 3 }];
    c.apply(EditCommand::SelectAllOccurrences);

    assert_eq!(c.carets.selections.len(), 1);
    assert_eq!(c.primary().head, 3);
}

#[test]
fn each_caret_keeps_its_own_column_through_a_short_line() {
    let mut c_fixture =
        Fixture::multi_caret("abcdefgh\nij\nklmnopqr\nABCDEFGH\nkl\nMNOPQRST\n", &[6, 25]);
    let mut c = c_fixture.core();
    c.apply(EditCommand::Move(Motion::Down));
    c.apply(EditCommand::Move(Motion::Down));
    let cols: Vec<usize> = c
        .carets
        .selections
        .iter()
        .map(|s| {
            {
                let crate::host::edit::buffer::BufferCoords(line, col) =
                    crate::host::edit::buffer::BufferCoords::from((&c.buffer, s.head));
                (line, col)
            }
            .1
        })
        .collect();
    assert_eq!(cols, vec![6, 4], "each caret homes on the column it left");
}

#[test]
fn backspace_restores_what_this_caret_overtyped() {
    let mut c_fixture = Fixture::multi_caret("abc\nxyz\n", &[0, 4]);
    let mut c = c_fixture.core();
    c.mode.value = EditMode::Replace;
    c.apply(EditCommand::OvertypeText("Q".into()));
    assert_eq!(Fixture::text_of(&c), "Qbc\nQyz\n");
    c.apply(EditCommand::DeleteBack);
    assert_eq!(Fixture::text_of(&c), "abc\nxyz\n");
}

#[test]
fn collapsing_keeps_the_caret_placed_last_even_when_it_sorts_first() {
    let mut c_fixture = Fixture::multi_caret("abcdef\n", &[4, 1]);
    let mut c = c_fixture.core();
    c.collapse_carets();
    assert_eq!(Fixture::heads(&c), vec![1]);
}

#[test]
fn adding_a_caret_below_twice_types_on_three_rows() {
    let mut c_fixture = Fixture::new("ab\ncd\nef\ngh\n");
    let mut c = c_fixture.core();
    c.set_caret(0);
    c.apply(EditCommand::AddCaretVertically(VerticalDirection::Down));
    c.apply(EditCommand::AddCaretVertically(VerticalDirection::Down));
    assert_eq!(c.caret_count(), 3, "the second one grew from the new caret");
    c.apply(EditCommand::InsertText(">".into()));
    assert_eq!(Fixture::text_of(&c), ">ab\n>cd\n>ef\ngh\n");
}

#[test]
fn a_sweep_leaves_the_active_caret_where_it_was() {
    let mut c_fixture = Fixture::new("ab\ncd\nef\n");
    let mut c = c_fixture.core();
    c.set_caret(0);
    c.apply(EditCommand::AddCaretVertically(VerticalDirection::Down));
    c.apply(EditCommand::AddCaretVertically(VerticalDirection::Down));
    c.apply(EditCommand::InsertText(">".into()));
    c.apply(EditCommand::CollapseCarets);
    let (line, _) = {
        let crate::host::edit::buffer::BufferCoords(line, col) =
            crate::host::edit::buffer::BufferCoords::from((&c.buffer, c.primary().head));
        (line, col)
    };
    assert_eq!(line, 2, "the caret the gesture ended on");
}

#[test]
fn adding_a_caret_past_the_last_row_adds_nothing() {
    let mut c_fixture = Fixture::new("ab\ncd\n");
    let mut c = c_fixture.core();
    c.set_caret(
        crate::host::edit::buffer::BufferOffset::from((
            &c.buffer,
            crate::host::edit::buffer::BufferCoords(2, 0),
        ))
        .0,
    );
    c.apply(EditCommand::AddCaretVertically(VerticalDirection::Down));
    assert_eq!(c.caret_count(), 1);
}

#[test]
fn untoggling_an_earlier_caret_does_not_move_which_one_is_active() {
    let mut c_fixture = Fixture::multi_caret("abcdef\n", &[1, 5, 3]);
    let mut c = c_fixture.core();
    c.toggle_caret(1);
    assert_eq!(Fixture::heads(&c), vec![3, 5]);
    c.collapse_carets();
    assert_eq!(
        Fixture::heads(&c),
        vec![3],
        "still the caret the user placed last"
    );
}

#[test]
fn typing_reaches_every_caret() {
    let mut c_fixture = Fixture::multi_caret("aa\nbb\ncc\n", &[0, 3, 6]);
    let mut c = c_fixture.core();
    c.apply(EditCommand::InsertText("X".into()));
    assert_eq!(Fixture::text_of(&c), "Xaa\nXbb\nXcc\n");
    assert_eq!(
        Fixture::heads(&c),
        vec![1, 5, 9],
        "each caret sits after its own insert"
    );
}

#[test]
fn a_multi_caret_edit_undoes_in_one_step() {
    let mut c_fixture = Fixture::multi_caret("aa\nbb\ncc\n", &[0, 3, 6]);
    let mut c = c_fixture.core();
    c.apply(EditCommand::InsertText("X".into()));
    c.apply(EditCommand::Undo);
    assert_eq!(Fixture::text_of(&c), "aa\nbb\ncc\n");
}

#[test]
fn deleting_reaches_every_caret() {
    let mut c_fixture = Fixture::multi_caret("aXa\nbXb\ncXc\n", &[2, 6, 10]);
    let mut c = c_fixture.core();
    c.apply(EditCommand::DeleteBack);
    assert_eq!(Fixture::text_of(&c), "aa\nbb\ncc\n");
    assert_eq!(Fixture::heads(&c), vec![1, 4, 7]);
}

#[test]
fn a_caret_that_runs_into_another_is_merged_away() {
    let mut c_fixture = Fixture::multi_caret("ab\n", &[1, 2]);
    let mut c = c_fixture.core();
    c.apply(EditCommand::DeleteBack);
    assert_eq!(Fixture::text_of(&c), "\n");
    assert_eq!(c.caret_count(), 1, "two carets collapsed onto one offset");
}

#[test]
fn toggling_an_existing_caret_takes_it_away() {
    let mut c_fixture = Fixture::multi_caret("abcdef\n", &[1, 3]);
    let mut c = c_fixture.core();
    c.toggle_caret(3);
    assert_eq!(c.caret_count(), 1);
    assert_eq!(Fixture::heads(&c), vec![1]);
}

#[test]
fn the_last_caret_cannot_be_removed() {
    let mut c_fixture = Fixture::new("abc\n");
    let mut c = c_fixture.core();
    c.set_caret(1);
    c.toggle_caret(1);
    assert_eq!(c.caret_count(), 1, "a buffer with no caret has no meaning");
}

#[test]
fn collapsing_leaves_the_caret_the_user_last_placed() {
    let mut c_fixture = Fixture::multi_caret("aa\nbb\ncc\n", &[0, 3, 6]);
    let mut c = c_fixture.core();
    c.collapse_carets();
    assert_eq!(c.caret_count(), 1);
}

#[test]
fn a_buffer_wide_command_runs_once_however_many_carets() {
    let mut c_fixture = Fixture::multi_caret("aa\nbb\ncc\n", &[0, 3, 6]);
    let mut c = c_fixture.core();
    c.apply(EditCommand::InsertText("X".into()));
    c.apply(EditCommand::Move(Motion::Right));
    c.apply(EditCommand::InsertText("Y".into()));
    assert_eq!(Fixture::text_of(&c), "XaYa\nXbYb\nXcYc\n");

    c.apply(EditCommand::Undo);
    assert_eq!(
        Fixture::text_of(&c),
        "Xaa\nXbb\nXcc\n",
        "one step back, not three"
    );
}

#[test]
fn every_caret_is_drawn_not_just_the_first() {
    let mut c_fixture = Fixture::multi_caret("aaaa\nbbbb\n", &[0, 5]);
    let mut c = c_fixture.core();
    c.apply(EditCommand::Select(Motion::Right));
    let spans = c.sel_spans(0, 10);
    assert_eq!(spans.len(), 2, "both selections render: {spans:?}");
}

#[test]
fn insert_text_moves_caret() {
    let mut c_fixture = Fixture::new("");
    let mut c = c_fixture.core();
    c.apply(EditCommand::InsertText("hi".into()));
    assert_eq!(Fixture::text_of(&c), "hi");
    assert_eq!(c.primary().head, 2);
    assert!(c.revision.dirty);
}

#[test]
fn backspace_deletes_prev_char() {
    let mut c_fixture = Fixture::new("ab");
    let mut c = c_fixture.core();
    c.set_caret(2);
    c.apply(EditCommand::DeleteBack);
    assert_eq!(Fixture::text_of(&c), "a");
}

#[test]
fn word_next_motion() {
    let mut c_fixture = Fixture::new("foo bar");
    let mut c = c_fixture.core();
    c.set_caret(0);
    c.apply(EditCommand::Move(Motion::WordNext));
    assert_eq!(c.primary().head, 4);
}

#[test]
fn bounded_horizontal_motion_stays_on_the_current_line() {
    let mut c_fixture = Fixture::new("ab\ncd");
    let mut c = c_fixture.core();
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

    c.set_caret(
        crate::host::edit::buffer::BufferOffset::from((
            &c.buffer,
            crate::host::edit::buffer::BufferCoords(0, 1),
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
        (0, 1)
    );
}

#[test]
fn normal_mode_clamps_every_cursor_target_to_a_line_cell() {
    let mut c_fixture = Fixture::new("ab\ncd");
    let mut c = c_fixture.core();
    c.mode.value = EditMode::Normal;

    c.set_caret(
        crate::host::edit::buffer::BufferOffset::from((
            &c.buffer,
            crate::host::edit::buffer::BufferCoords(0, 0),
        ))
        .0,
    );
    c.apply(EditCommand::Move(Motion::LineEnd));
    assert_eq!(
        {
            let crate::host::edit::buffer::BufferCoords(line, col) =
                crate::host::edit::buffer::BufferCoords::from((&c.buffer, c.primary().head));
            (line, col)
        },
        (0, 1)
    );

    c.apply(EditCommand::Move(Motion::DocEnd));
    assert_eq!(
        {
            let crate::host::edit::buffer::BufferCoords(line, col) =
                crate::host::edit::buffer::BufferCoords::from((&c.buffer, c.primary().head));
            (line, col)
        },
        (1, 1)
    );

    c.apply(EditCommand::Move(Motion::WordNext));
    assert_eq!(
        {
            let crate::host::edit::buffer::BufferCoords(line, col) =
                crate::host::edit::buffer::BufferCoords::from((&c.buffer, c.primary().head));
            (line, col)
        },
        (1, 1)
    );

    c.mode.value = EditMode::Insert;
    c.set_caret(
        crate::host::edit::buffer::BufferOffset::from((
            &c.buffer,
            crate::host::edit::buffer::BufferCoords(0, 2),
        ))
        .0,
    );
    c.apply(EditCommand::SetMode(EditMode::Normal));
    assert_eq!(
        {
            let crate::host::edit::buffer::BufferCoords(line, col) =
                crate::host::edit::buffer::BufferCoords::from((&c.buffer, c.primary().head));
            (line, col)
        },
        (0, 1)
    );
}

#[test]
fn paragraph_motion_moves_between_visible_paragraph_starts() {
    let mut c_fixture = Fixture::new("one\ntwo\n\nthree\nfour\n\nfive\n");
    let mut c = c_fixture.core();
    c.set_caret(
        crate::host::edit::buffer::BufferOffset::from((
            &c.buffer,
            crate::host::edit::buffer::BufferCoords(1, 2),
        ))
        .0,
    );
    c.apply(EditCommand::Move(Motion::ParagraphNext));
    assert_eq!(
        {
            let crate::host::edit::buffer::BufferCoords(line, col) =
                crate::host::edit::buffer::BufferCoords::from((&c.buffer, c.primary().head));
            (line, col)
        },
        (3, 0)
    );
    c.apply(EditCommand::Move(Motion::ParagraphPrev));
    assert_eq!(
        {
            let crate::host::edit::buffer::BufferCoords(line, col) =
                crate::host::edit::buffer::BufferCoords::from((&c.buffer, c.primary().head));
            (line, col)
        },
        (0, 0)
    );

    c.apply(EditCommand::Move(Motion::ParagraphPrev));
    assert_eq!(
        {
            let crate::host::edit::buffer::BufferCoords(line, col) =
                crate::host::edit::buffer::BufferCoords::from((&c.buffer, c.primary().head));
            (line, col)
        },
        (0, 0)
    );

    c.set_caret(
        crate::host::edit::buffer::BufferOffset::from((
            &c.buffer,
            crate::host::edit::buffer::BufferCoords(6, 0),
        ))
        .0,
    );
    c.apply(EditCommand::Move(Motion::ParagraphNext));
    assert_eq!(
        {
            let crate::host::edit::buffer::BufferCoords(line, col) =
                crate::host::edit::buffer::BufferCoords::from((&c.buffer, c.primary().head));
            (line, col)
        },
        (6, 0)
    );
}

#[test]
fn visual_delete_covers_the_character_under_the_cursor() {
    let mut c_fixture = Fixture::new("abcdef");
    let mut c = c_fixture.core();
    c.set_caret(1);
    c.mode.value = EditMode::Visual;
    c.apply(EditCommand::Select(Motion::Right));
    c.apply(EditCommand::Select(Motion::Right));
    c.apply(Fixture::op(Operator::Delete, Target::Selection));
    assert_eq!(Fixture::text_of(&c), "aef");
}

#[test]
fn delete_range_word() {
    let mut c_fixture = Fixture::new("foo bar");
    let mut c = c_fixture.core();
    c.set_caret(0);
    c.apply(Fixture::op(
        Operator::Delete,
        Target::Motion(Motion::WordNext, 1),
    ));
    assert_eq!(Fixture::text_of(&c), "bar");
}

#[test]
fn find_char_lands_on_or_before_the_target() {
    let mut c_fixture = Fixture::new("alpha, beta, gamma");
    let mut c = c_fixture.core();
    c.mode.value = EditMode::Normal;
    c.set_caret(0);
    c.apply(EditCommand::Move(Motion::FindChar {
        ch: ',',
        forward: true,
        till: false,
    }));
    assert_eq!(c.primary().head, 5);
    c.set_caret(0);
    c.apply(EditCommand::Move(Motion::FindChar {
        ch: ',',
        forward: true,
        till: true,
    }));
    assert_eq!(c.primary().head, 4);
}

#[test]
fn find_char_stays_on_the_cursor_line() {
    let mut c_fixture = Fixture::new("abc\nx,y\n");
    let mut c = c_fixture.core();
    c.mode.value = EditMode::Normal;
    c.set_caret(0);
    c.apply(EditCommand::Move(Motion::FindChar {
        ch: ',',
        forward: true,
        till: false,
    }));
    assert_eq!(c.primary().head, 0);
}

#[test]
fn forward_find_is_inclusive_as_an_operator_target() {
    let mut c_fixture = Fixture::new("alpha, beta");
    let mut c = c_fixture.core();
    c.mode.value = EditMode::Normal;
    c.set_caret(0);
    c.apply(Fixture::op(
        Operator::Delete,
        Target::Motion(
            Motion::FindChar {
                ch: ',',
                forward: true,
                till: true,
            },
            1,
        ),
    ));
    assert_eq!(Fixture::text_of(&c), ", beta");
}
