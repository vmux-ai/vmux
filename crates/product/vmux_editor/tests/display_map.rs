use bevy_app::prelude::*;
use bevy_ecs::component::StorageType;
use bevy_ecs::message::Messages;
use bevy_ecs::prelude::*;

use vmux_editor::display_map::{
    BufferPoint, BufferPointOf, DisplayMapBuffer, DisplayMapPlugin, DisplayPoint, DisplayPointOf,
    DisplayProjection, DisplayProjectionUpdated, DisplayRow, FoldCollapsed, FoldSpan, InlineBlock,
    InlineBlockKind, InlineBlockPlacement, SetSoftWrapRequest, SoftWrapConfig, ToggleFoldRequest,
};
use vmux_editor::rope::{LineCount, LineSlice, Rope, RopeInsert};

fn test_app() -> App {
    let mut app = App::new();
    app.add_plugins(DisplayMapPlugin);
    app
}

fn drain_updates(app: &mut App) -> Vec<DisplayProjectionUpdated> {
    app.world_mut()
        .resource_mut::<Messages<DisplayProjectionUpdated>>()
        .drain()
        .collect()
}

fn line_char_len(rope: &Rope, line: u32) -> u32 {
    LineSlice::from((rope, line as usize))
        .0
        .into_iter()
        .filter(|ch| !matches!(ch, '\n' | '\r'))
        .count() as u32
}

#[test]
fn fold_collapsed_uses_sparse_set_storage() {
    let mut world = World::new();
    let id = world.register_component::<FoldCollapsed>();
    assert_eq!(
        world
            .components()
            .get_info(id)
            .expect("FoldCollapsed info")
            .storage_type(),
        StorageType::SparseSet
    );
}

#[test]
fn fold_toggle_snaps_hidden_lines_and_emits_updates_only_when_dirty() {
    let mut app = test_app();
    let rope = Rope::from("line0\nheader1\nbody2\nbody3\nbody4\nline5\nline6\nline7");
    let buffer = app
        .world_mut()
        .spawn(DisplayMapBuffer { rope, revision: 1 })
        .id();
    let fold = app
        .world_mut()
        .spawn((
            FoldSpan {
                start_line: 1,
                end_line: 4,
            },
            ChildOf(buffer),
        ))
        .id();

    app.update();
    let initial_updates = drain_updates(&mut app);
    assert_eq!(
        initial_updates,
        vec![DisplayProjectionUpdated {
            buffer,
            total_rows: 8,
            revision: 1,
        }]
    );

    app.update();
    assert!(drain_updates(&mut app).is_empty());

    app.world_mut().write_message(ToggleFoldRequest { fold });
    app.update();

    let collapse_updates = drain_updates(&mut app);
    assert_eq!(
        collapse_updates,
        vec![DisplayProjectionUpdated {
            buffer,
            total_rows: 5,
            revision: 1,
        }]
    );
    assert!(app.world().get::<FoldCollapsed>(fold).is_some());

    let proj = app
        .world()
        .get::<DisplayProjection>(buffer)
        .expect("projection");
    assert_eq!(proj.total_rows, 5);
    assert_eq!(proj.projected_revision, 1);
    assert_eq!(
        proj.rows,
        vec![
            DisplayRow::Text {
                buffer_line: 0,
                start_col: 0,
                end_col: 5,
                folded_after: None,
            },
            DisplayRow::Text {
                buffer_line: 1,
                start_col: 0,
                end_col: 7,
                folded_after: Some(3),
            },
            DisplayRow::Text {
                buffer_line: 5,
                start_col: 0,
                end_col: 5,
                folded_after: None,
            },
            DisplayRow::Text {
                buffer_line: 6,
                start_col: 0,
                end_col: 5,
                folded_after: None,
            },
            DisplayRow::Text {
                buffer_line: 7,
                start_col: 0,
                end_col: 5,
                folded_after: None,
            },
        ]
    );

    for hidden_line in 2..=4 {
        let mapped = DisplayPoint::from(DisplayPointOf(
            proj,
            BufferPoint {
                line: hidden_line,
                col: 2,
            },
        ));
        assert_eq!(mapped, DisplayPoint { row: 1, col: 7 });
    }
    assert_eq!(
        DisplayPoint::from(DisplayPointOf(proj, BufferPoint { line: 5, col: 3 })),
        DisplayPoint { row: 2, col: 3 }
    );
    assert_eq!(
        Option::<BufferPoint>::from(BufferPointOf(proj, DisplayPoint { row: 2, col: 3 })),
        Some(BufferPoint { line: 5, col: 3 })
    );

    app.world_mut().write_message(ToggleFoldRequest { fold });
    app.world_mut().write_message(ToggleFoldRequest { fold });
    app.update();
    assert!(drain_updates(&mut app).is_empty());
    assert!(app.world().get::<FoldCollapsed>(fold).is_some());

    app.world_mut().write_message(ToggleFoldRequest { fold });
    app.update();
    let unfold_updates = drain_updates(&mut app);
    assert_eq!(
        unfold_updates,
        vec![DisplayProjectionUpdated {
            buffer,
            total_rows: 8,
            revision: 1,
        }]
    );
    assert!(app.world().get::<FoldCollapsed>(fold).is_none());

    let proj = app
        .world()
        .get::<DisplayProjection>(buffer)
        .expect("projection");
    assert_eq!(
        DisplayPoint::from(DisplayPointOf(proj, BufferPoint { line: 5, col: 3 })),
        DisplayPoint { row: 5, col: 3 }
    );
}

#[test]
fn nested_overlapping_chained_and_removed_folds_reconcile_deterministically() {
    let mut app = test_app();
    let rope = Rope::from("l0\nl1\nl2\nl3\nl4\nl5\nl6\nl7\nl8");
    let buffer = app
        .world_mut()
        .spawn(DisplayMapBuffer { rope, revision: 2 })
        .id();
    let outer = app
        .world_mut()
        .spawn((
            FoldSpan {
                start_line: 1,
                end_line: 6,
            },
            FoldCollapsed,
            ChildOf(buffer),
        ))
        .id();
    let _inner = app
        .world_mut()
        .spawn((
            FoldSpan {
                start_line: 2,
                end_line: 4,
            },
            FoldCollapsed,
            ChildOf(buffer),
        ))
        .id();
    let _degenerate = app
        .world_mut()
        .spawn((
            FoldSpan {
                start_line: 5,
                end_line: 5,
            },
            FoldCollapsed,
            ChildOf(buffer),
        ))
        .id();

    app.update();
    let _ = drain_updates(&mut app);
    let proj = app
        .world()
        .get::<DisplayProjection>(buffer)
        .expect("projection");
    assert_eq!(proj.total_rows, 4);
    assert_eq!(
        proj.rows[1],
        DisplayRow::Text {
            buffer_line: 1,
            start_col: 0,
            end_col: 2,
            folded_after: Some(5),
        }
    );
    for hidden in 2..=6 {
        assert_eq!(
            DisplayPoint::from(DisplayPointOf(
                proj,
                BufferPoint {
                    line: hidden,
                    col: 1
                }
            )),
            DisplayPoint { row: 1, col: 2 }
        );
    }

    app.world_mut()
        .write_message(ToggleFoldRequest { fold: outer });
    app.update();
    let _ = drain_updates(&mut app);
    let proj = app
        .world()
        .get::<DisplayProjection>(buffer)
        .expect("projection");
    assert_eq!(proj.total_rows, 7);
    assert_eq!(
        proj.rows[1],
        DisplayRow::Text {
            buffer_line: 1,
            start_col: 0,
            end_col: 2,
            folded_after: None,
        }
    );
    assert_eq!(
        proj.rows[2],
        DisplayRow::Text {
            buffer_line: 2,
            start_col: 0,
            end_col: 2,
            folded_after: Some(2),
        }
    );
    assert_eq!(
        DisplayPoint::from(DisplayPointOf(proj, BufferPoint { line: 4, col: 0 })),
        DisplayPoint { row: 2, col: 2 }
    );
    assert_eq!(
        DisplayPoint::from(DisplayPointOf(proj, BufferPoint { line: 5, col: 1 })),
        DisplayPoint { row: 3, col: 1 }
    );

    let overlap_a = app
        .world_mut()
        .spawn((
            FoldSpan {
                start_line: 4,
                end_line: 7,
            },
            FoldCollapsed,
            ChildOf(buffer),
        ))
        .id();
    let overlap_b = app
        .world_mut()
        .spawn((
            FoldSpan {
                start_line: 7,
                end_line: 20,
            },
            FoldCollapsed,
            ChildOf(buffer),
        ))
        .id();
    app.update();
    let _ = drain_updates(&mut app);
    let proj = app
        .world()
        .get::<DisplayProjection>(buffer)
        .expect("projection");
    assert_eq!(proj.total_rows, 3);
    assert_eq!(
        proj.rows[2],
        DisplayRow::Text {
            buffer_line: 2,
            start_col: 0,
            end_col: 2,
            folded_after: Some(6),
        }
    );
    for hidden in 3..=8 {
        assert_eq!(
            DisplayPoint::from(DisplayPointOf(
                proj,
                BufferPoint {
                    line: hidden,
                    col: 0
                }
            )),
            DisplayPoint { row: 2, col: 2 }
        );
    }

    let _ = (overlap_a, overlap_b);
    let solo_buf = app
        .world_mut()
        .spawn(DisplayMapBuffer {
            rope: Rope::from("a\nb\nc\nd"),
            revision: 1,
        })
        .id();
    let solo_fold = app
        .world_mut()
        .spawn((
            FoldSpan {
                start_line: 0,
                end_line: 2,
            },
            FoldCollapsed,
            ChildOf(solo_buf),
        ))
        .id();
    app.update();
    assert_eq!(
        app.world()
            .get::<DisplayProjection>(solo_buf)
            .expect("projection")
            .total_rows,
        2
    );
    app.world_mut().entity_mut(solo_fold).despawn();
    app.update();
    assert_eq!(
        app.world()
            .get::<DisplayProjection>(solo_buf)
            .expect("projection")
            .total_rows,
        4
    );
}

#[test]
fn soft_wrap_handles_utf8_tabs_and_dynamic_config_updates() {
    let mut app = test_app();
    let rope = Rope::from("日本語abc\n\tabcdef\ne\u{0301}wxyz\n🚀🔥z");
    let buffer = app
        .world_mut()
        .spawn((
            DisplayMapBuffer {
                rope: rope.clone(),
                revision: 3,
            },
            SoftWrapConfig {
                max_columns: Some(5),
                tab_width: 4,
            },
        ))
        .id();

    app.update();
    let _ = drain_updates(&mut app);

    let proj = app
        .world()
        .get::<DisplayProjection>(buffer)
        .expect("projection");
    assert_eq!(
        proj.rows,
        vec![
            DisplayRow::Text {
                buffer_line: 0,
                start_col: 0,
                end_col: 2,
                folded_after: None,
            },
            DisplayRow::Text {
                buffer_line: 0,
                start_col: 2,
                end_col: 6,
                folded_after: None,
            },
            DisplayRow::Text {
                buffer_line: 1,
                start_col: 0,
                end_col: 2,
                folded_after: None,
            },
            DisplayRow::Text {
                buffer_line: 1,
                start_col: 2,
                end_col: 7,
                folded_after: None,
            },
            DisplayRow::Text {
                buffer_line: 2,
                start_col: 0,
                end_col: 6,
                folded_after: None,
            },
            DisplayRow::Text {
                buffer_line: 3,
                start_col: 0,
                end_col: 3,
                folded_after: None,
            },
        ]
    );

    for line in 0..LineCount::from(&rope).0 as u32 {
        let len = line_char_len(&rope, line);
        for col in 0..=len {
            let bp = BufferPoint { line, col };
            let dp = DisplayPoint::from(DisplayPointOf(proj, bp));
            assert_eq!(
                Option::<BufferPoint>::from(BufferPointOf(proj, dp)),
                Some(bp)
            );
        }
    }

    app.world_mut().write_message(SetSoftWrapRequest {
        buffer,
        config: SoftWrapConfig {
            max_columns: Some(5),
            tab_width: 4,
        },
    });
    app.update();
    assert!(drain_updates(&mut app).is_empty());

    app.world_mut().write_message(SetSoftWrapRequest {
        buffer,
        config: SoftWrapConfig {
            max_columns: Some(3),
            tab_width: 8,
        },
    });
    app.update();
    let updates = drain_updates(&mut app);
    assert_eq!(updates.len(), 1);
    assert_eq!(updates[0].buffer, buffer);

    let proj = app
        .world()
        .get::<DisplayProjection>(buffer)
        .expect("projection");
    assert_eq!(
        proj.rows[0],
        DisplayRow::Text {
            buffer_line: 0,
            start_col: 0,
            end_col: 1,
            folded_after: None,
        }
    );
    assert_eq!(
        proj.rows[1],
        DisplayRow::Text {
            buffer_line: 0,
            start_col: 1,
            end_col: 2,
            folded_after: None,
        }
    );
    assert_eq!(
        proj.rows[2],
        DisplayRow::Text {
            buffer_line: 0,
            start_col: 2,
            end_col: 4,
            folded_after: None,
        }
    );
    assert_eq!(
        proj.rows[4],
        DisplayRow::Text {
            buffer_line: 1,
            start_col: 0,
            end_col: 1,
            folded_after: None,
        }
    );
    assert_eq!(
        proj.rows[5],
        DisplayRow::Text {
            buffer_line: 1,
            start_col: 1,
            end_col: 4,
            folded_after: None,
        }
    );

    app.world_mut().write_message(SetSoftWrapRequest {
        buffer,
        config: SoftWrapConfig {
            max_columns: None,
            tab_width: 0,
        },
    });
    app.update();
    let proj = app
        .world()
        .get::<DisplayProjection>(buffer)
        .expect("projection");
    assert_eq!(proj.total_rows, 4);
}

#[test]
fn inline_blocks_shift_rows_above_and_below_and_return_none_on_block_rows() {
    let mut app = test_app();
    let rope = Rope::from("alpha\nbeta\ngamma");
    let buffer = app
        .world_mut()
        .spawn(DisplayMapBuffer { rope, revision: 4 })
        .id();
    let diff = app
        .world_mut()
        .spawn((
            InlineBlock {
                anchor_line: 0,
                height_rows: 2,
                kind: InlineBlockKind::DiffHunk,
                placement: InlineBlockPlacement::Above,
            },
            ChildOf(buffer),
        ))
        .id();
    let diag = app
        .world_mut()
        .spawn((
            InlineBlock {
                anchor_line: 1,
                height_rows: 1,
                kind: InlineBlockKind::Diagnostic,
                placement: InlineBlockPlacement::Below,
            },
            ChildOf(buffer),
        ))
        .id();
    let suggestion = app
        .world_mut()
        .spawn((
            InlineBlock {
                anchor_line: 2,
                height_rows: 2,
                kind: InlineBlockKind::Suggestion,
                placement: InlineBlockPlacement::Above,
            },
            ChildOf(buffer),
        ))
        .id();

    app.update();
    let _ = drain_updates(&mut app);

    let proj = app
        .world()
        .get::<DisplayProjection>(buffer)
        .expect("projection");
    assert_eq!(proj.total_rows, 8);
    assert_eq!(
        proj.rows,
        vec![
            DisplayRow::InlineBlock {
                block: diff,
                anchor_line: 0,
                kind: InlineBlockKind::DiffHunk,
                row_in_block: 0,
            },
            DisplayRow::InlineBlock {
                block: diff,
                anchor_line: 0,
                kind: InlineBlockKind::DiffHunk,
                row_in_block: 1,
            },
            DisplayRow::Text {
                buffer_line: 0,
                start_col: 0,
                end_col: 5,
                folded_after: None,
            },
            DisplayRow::Text {
                buffer_line: 1,
                start_col: 0,
                end_col: 4,
                folded_after: None,
            },
            DisplayRow::InlineBlock {
                block: diag,
                anchor_line: 1,
                kind: InlineBlockKind::Diagnostic,
                row_in_block: 0,
            },
            DisplayRow::InlineBlock {
                block: suggestion,
                anchor_line: 2,
                kind: InlineBlockKind::Suggestion,
                row_in_block: 0,
            },
            DisplayRow::InlineBlock {
                block: suggestion,
                anchor_line: 2,
                kind: InlineBlockKind::Suggestion,
                row_in_block: 1,
            },
            DisplayRow::Text {
                buffer_line: 2,
                start_col: 0,
                end_col: 5,
                folded_after: None,
            },
        ]
    );

    assert_eq!(
        DisplayPoint::from(DisplayPointOf(proj, BufferPoint { line: 0, col: 2 })),
        DisplayPoint { row: 2, col: 2 }
    );
    assert_eq!(
        DisplayPoint::from(DisplayPointOf(proj, BufferPoint { line: 1, col: 4 })),
        DisplayPoint { row: 3, col: 4 }
    );
    assert_eq!(
        DisplayPoint::from(DisplayPointOf(proj, BufferPoint { line: 2, col: 1 })),
        DisplayPoint { row: 7, col: 1 }
    );
    for block_row in [0, 1, 4, 5, 6, 99] {
        assert_eq!(
            Option::<BufferPoint>::from(BufferPointOf(
                proj,
                DisplayPoint {
                    row: block_row,
                    col: 0,
                }
            )),
            None
        );
    }

    app.world_mut()
        .get_mut::<InlineBlock>(diag)
        .expect("diag")
        .height_rows = 3;
    app.update();
    assert_eq!(
        app.world()
            .get::<DisplayProjection>(buffer)
            .expect("projection")
            .total_rows,
        10
    );

    app.world_mut().entity_mut(suggestion).despawn();
    app.update();
    assert_eq!(
        app.world()
            .get::<DisplayProjection>(buffer)
            .expect("projection")
            .total_rows,
        8
    );
}

#[test]
fn combined_fold_wrap_blocks_roundtrip_and_child_of_cascade_despawn() {
    let mut app = test_app();
    let rope = Rope::from(
        "top\nfn display_header()\n    hidden_body_1\n    hidden_body_2\n\tafter_日本_tail\nend",
    );
    let buffer = app
        .world_mut()
        .spawn((
            DisplayMapBuffer {
                rope: rope.clone(),
                revision: 10,
            },
            SoftWrapConfig {
                max_columns: Some(10),
                tab_width: 4,
            },
        ))
        .id();
    let fold = app
        .world_mut()
        .spawn((
            FoldSpan {
                start_line: 1,
                end_line: 3,
            },
            FoldCollapsed,
            ChildOf(buffer),
        ))
        .id();
    let above_header = app
        .world_mut()
        .spawn((
            InlineBlock {
                anchor_line: 1,
                height_rows: 1,
                kind: InlineBlockKind::DiffHunk,
                placement: InlineBlockPlacement::Above,
            },
            ChildOf(buffer),
        ))
        .id();
    let hidden_diag = app
        .world_mut()
        .spawn((
            InlineBlock {
                anchor_line: 2,
                height_rows: 2,
                kind: InlineBlockKind::Diagnostic,
                placement: InlineBlockPlacement::Below,
            },
            ChildOf(buffer),
        ))
        .id();
    let below_tail = app
        .world_mut()
        .spawn((
            InlineBlock {
                anchor_line: 4,
                height_rows: 1,
                kind: InlineBlockKind::Suggestion,
                placement: InlineBlockPlacement::Below,
            },
            ChildOf(buffer),
        ))
        .id();

    app.update();
    let _ = drain_updates(&mut app);

    let proj = app
        .world()
        .get::<DisplayProjection>(buffer)
        .expect("projection");
    assert_eq!(proj.projected_revision, 10);
    assert_eq!(
        proj.rows,
        vec![
            DisplayRow::Text {
                buffer_line: 0,
                start_col: 0,
                end_col: 3,
                folded_after: None,
            },
            DisplayRow::InlineBlock {
                block: above_header,
                anchor_line: 1,
                kind: InlineBlockKind::DiffHunk,
                row_in_block: 0,
            },
            DisplayRow::Text {
                buffer_line: 1,
                start_col: 0,
                end_col: 10,
                folded_after: None,
            },
            DisplayRow::Text {
                buffer_line: 1,
                start_col: 10,
                end_col: 19,
                folded_after: Some(2),
            },
            DisplayRow::Text {
                buffer_line: 4,
                start_col: 0,
                end_col: 7,
                folded_after: None,
            },
            DisplayRow::Text {
                buffer_line: 4,
                start_col: 7,
                end_col: 14,
                folded_after: None,
            },
            DisplayRow::InlineBlock {
                block: below_tail,
                anchor_line: 4,
                kind: InlineBlockKind::Suggestion,
                row_in_block: 0,
            },
            DisplayRow::Text {
                buffer_line: 5,
                start_col: 0,
                end_col: 3,
                folded_after: None,
            },
        ]
    );

    for visible_line in [0u32, 1, 4, 5] {
        let len = line_char_len(&rope, visible_line);
        for col in 0..=len {
            let bp = BufferPoint {
                line: visible_line,
                col,
            };
            let dp = DisplayPoint::from(DisplayPointOf(proj, bp));
            assert_eq!(
                Option::<BufferPoint>::from(BufferPointOf(proj, dp)),
                Some(bp)
            );
        }
    }
    for hidden_line in [2u32, 3] {
        assert_eq!(
            DisplayPoint::from(DisplayPointOf(
                proj,
                BufferPoint {
                    line: hidden_line,
                    col: 4,
                }
            )),
            DisplayPoint { row: 3, col: 9 }
        );
    }

    app.world_mut().write_message(ToggleFoldRequest { fold });
    app.update();
    let _ = drain_updates(&mut app);
    let proj = app
        .world()
        .get::<DisplayProjection>(buffer)
        .expect("projection");
    assert!(proj.rows.iter().any(|row| {
        matches!(
            row,
            DisplayRow::InlineBlock {
                block,
                anchor_line: 2,
                kind: InlineBlockKind::Diagnostic,
                row_in_block: 1,
            } if *block == hidden_diag
        )
    }));

    {
        let mut buf = app
            .world_mut()
            .get_mut::<DisplayMapBuffer>(buffer)
            .expect("buffer");
        let _ = RopeInsert::from((&mut buf.rope, 0, "new_line\n"));
        buf.revision = 11;
    }
    app.update();
    let updates = drain_updates(&mut app);
    assert_eq!(updates.len(), 1);
    assert_eq!(updates[0].revision, 11);
    assert_eq!(
        app.world()
            .get::<DisplayProjection>(buffer)
            .expect("projection")
            .projected_revision,
        11
    );

    app.world_mut().entity_mut(buffer).despawn();
    for child in [fold, above_header, hidden_diag, below_tail] {
        assert!(app.world().get_entity(child).is_err());
    }
}
