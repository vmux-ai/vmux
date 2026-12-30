use std::collections::HashSet;

use vmux_ui::components::virtual_list::{
    ExtractedVirtualRange, VirtualListRow, VirtualRange, VirtualRangePlan,
};

use crate::event::{DiffKind, DiffLine, GitDiffRow, GitDiffViewport, StyledSpan};

use super::super::geometry::{
    DIFF_FILE_HEADER_HEIGHT, DIFF_LINE_HEIGHT, DIFF_SECTION_GAP, DiffVirtualModel,
};
use super::super::layout::{DiffLayout, DiffLayoutCache, DiffSection};
use super::super::layout_update::{
    DiffDerivedCache, DiffFingerprint, DiffFingerprints, ViewedFiles,
};
use super::super::section::DiffGapRange;
use super::super::section_body::{DiffNextRequest, DiffNextRequestKey};

#[test]
fn editable_hunk_controls_contribute_height_but_read_only_diffs_do_not() {
    let mut lines = Vec::new();
    for (hunk, number) in [(1, 1), (1, 2), (2, 10), (2, 11)] {
        lines.push(DiffLine {
            kind: DiffKind::Add,
            old_no: None,
            new_no: Some(number),
            hunk: Some(hunk),
            spans: Vec::new(),
        });
    }
    let rows = (0..4).map(GitDiffRow::Line).collect::<Vec<_>>();
    let fingerprints = DiffFingerprints::default();
    let read_only = DiffLayout::group(&lines, &rows, &[], &fingerprints, false);
    let editable = DiffLayout::group(&lines, &rows, &[], &fingerprints, true);
    let read_model = DiffVirtualModel::from((&read_only, "read", &HashSet::new()));
    let edit_model = DiffVirtualModel::from((&editable, "edit", &HashSet::new()));
    assert_eq!(edit_model.total_height() - read_model.total_height(), 72.0);
    assert_eq!(
        editable.sections[0].row_offsets.as_slice(),
        [0.0, 20.0, 76.0, 96.0, 152.0]
    );
}

#[test]
fn next_diff_request_is_claimed_once_per_loaded_window() {
    let request = DiffNextRequest::default();
    let first = DiffNextRequestKey {
        generation: 4,
        revision: 1,
    };
    let appended = DiffNextRequestKey {
        generation: 4,
        revision: 2,
    };

    assert_ne!(request.next.replace(Some(first)), Some(first));
    assert_eq!(request.next.replace(Some(first)), Some(first));
    assert_ne!(request.next.replace(Some(appended)), Some(appended));
}

#[test]
fn diff_prefetches_when_a_placeholder_approaches_the_render_window() {
    let mut loaded = DiffSection::new(Some("src/loaded.rs".to_string()), None);
    for index in 0..300 {
        loaded.push(GitDiffRow::Line(index), false);
    }
    let layout = DiffLayout {
        sections: vec![
            loaded,
            DiffSection::placeholder("src/pending.rs".to_string()),
        ],
    };
    let model = DiffVirtualModel::from((&layout, "branch", &HashSet::new()));

    assert_eq!(model.prioritized_placeholder_at(0.0, 800.0), None);
    assert_eq!(
        model.prioritized_placeholder_at(5_200.0, 800.0),
        Some("src/pending.rs".to_string())
    );
}

#[test]
fn the_visible_placeholder_has_priority_over_an_earlier_overscan_file() {
    let layout = DiffLayout {
        sections: vec![
            DiffSection::placeholder("before.rs".to_string()),
            DiffSection::placeholder("visible.rs".to_string()),
            DiffSection::placeholder("after.rs".to_string()),
        ],
    };
    let model = DiffVirtualModel::from((&layout, "branch", &HashSet::new()));
    let visible_top = model.file_offset("visible.rs").expect("visible offset") + 1.0;

    assert_eq!(
        model.prioritized_placeholder_at(visible_top, 100.0),
        Some("visible.rs".to_string())
    );
}

#[test]
fn appended_diff_rebuilds_only_the_changed_layout_tail() {
    let file = |path: &str| DiffLine {
        kind: DiffKind::Hunk,
        old_no: None,
        new_no: None,
        hunk: None,
        spans: vec![StyledSpan {
            text: path.to_string(),
            light_fg: [0; 3],
            dark_fg: [0; 3],
            bold: false,
            italic: false,
        }],
    };
    let content = |number| DiffLine {
        kind: DiffKind::Add,
        old_no: None,
        new_no: Some(number),
        hunk: Some(number),
        spans: Vec::new(),
    };
    let expected = vec![
        "first.rs".to_string(),
        "second.rs".to_string(),
        "third.rs".to_string(),
    ];
    let mut viewport = GitDiffViewport {
        generation: 7,
        revision: 1,
        first_line: 0,
        total_lines: 6,
        has_more: true,
        lines: vec![file("first.rs"), content(1), file("second.rs"), content(2)],
        markers: Vec::new(),
        error: String::new(),
    };
    let mut derived = DiffDerivedCache::default();
    derived.update(Some(&viewport), None);
    let mut layout = DiffLayoutCache::default();
    layout.update(
        Some(&viewport),
        &[
            GitDiffRow::Line(0),
            GitDiffRow::Line(1),
            GitDiffRow::Line(2),
            GitDiffRow::Line(3),
        ],
        &expected,
        &derived.fingerprints,
        None,
        false,
    );
    let first = layout.layout.sections[0].clone();

    viewport.revision = 2;
    viewport.has_more = false;
    viewport.lines.extend([file("third.rs"), content(3)]);
    derived.update(Some(&viewport), Some(3));
    let revision = layout.update(
        Some(&viewport),
        &[
            GitDiffRow::Line(0),
            GitDiffRow::Line(1),
            GitDiffRow::Line(2),
            GitDiffRow::Line(3),
            GitDiffRow::Line(4),
            GitDiffRow::Line(5),
        ],
        &expected,
        &derived.fingerprints,
        Some(3),
        false,
    );

    assert_eq!(revision.changed_from, 1);
    assert!(layout.layout.sections[0] == first);
    assert!(
        layout
            .layout
            .sections
            .iter()
            .all(|section| !section.placeholder)
    );
}

#[test]
fn full_row_projection_rebuilds_at_the_same_viewport_revision() {
    let lines = vec![
        DiffLine {
            kind: DiffKind::Hunk,
            old_no: None,
            new_no: None,
            hunk: None,
            spans: vec![StyledSpan {
                text: "file.rs".to_string(),
                light_fg: [0; 3],
                dark_fg: [0; 3],
                bold: false,
                italic: false,
            }],
        },
        DiffLine {
            kind: DiffKind::Context,
            old_no: Some(1),
            new_no: Some(1),
            hunk: Some(1),
            spans: Vec::new(),
        },
        DiffLine {
            kind: DiffKind::Context,
            old_no: Some(2),
            new_no: Some(2),
            hunk: Some(1),
            spans: Vec::new(),
        },
        DiffLine {
            kind: DiffKind::Context,
            old_no: Some(3),
            new_no: Some(3),
            hunk: Some(1),
            spans: Vec::new(),
        },
    ];
    let viewport = GitDiffViewport {
        generation: 1,
        revision: 1,
        first_line: 0,
        total_lines: 4,
        has_more: false,
        lines: lines.clone(),
        markers: Vec::new(),
        error: String::new(),
    };
    let fingerprints = DiffFingerprints::of(&lines);
    let mut layout = DiffLayoutCache::default();
    layout.update(
        Some(&viewport),
        &[
            GitDiffRow::Line(0),
            GitDiffRow::Gap {
                start: 1,
                end: 4,
                reveal_start: 1,
                reveal_end: 4,
            },
        ],
        &[],
        &fingerprints,
        None,
        false,
    );
    assert_eq!(layout.layout.sections[0].rows.len(), 1);

    layout.update(
        Some(&viewport),
        &[
            GitDiffRow::Line(0),
            GitDiffRow::Line(1),
            GitDiffRow::Line(2),
            GitDiffRow::Line(3),
        ],
        &[],
        &fingerprints,
        None,
        false,
    );

    assert_eq!(layout.layout.sections[0].rows.len(), 3);
}

#[test]
fn large_middle_gap_offers_both_chunk_directions() {
    let gap = DiffGapRange {
        start: 40,
        end: 140,
        total: 200,
    };

    assert_eq!(
        <(Option<(u32, u32)>, Option<(u32, u32)>)>::from(gap),
        (Some((120, 140)), Some((40, 60)))
    );
}

#[test]
fn edge_gap_only_expands_toward_the_file_edge() {
    let top = DiffGapRange {
        start: 0,
        end: 100,
        total: 200,
    };
    let bottom = DiffGapRange {
        start: 100,
        end: 200,
        total: 200,
    };

    assert_eq!(
        <(Option<(u32, u32)>, Option<(u32, u32)>)>::from(top),
        (Some((80, 100)), None)
    );
    assert_eq!(
        <(Option<(u32, u32)>, Option<(u32, u32)>)>::from(bottom),
        (None, Some((100, 120)))
    );
}

#[test]
fn virtualized_diff_keeps_the_full_scroll_height_and_sticky_header() {
    let mut section = DiffSection::new(Some("src/lib.rs".to_string()), None);
    for index in 0..500 {
        section.push(GitDiffRow::Line(index), false);
    }
    let layout = DiffLayout {
        sections: vec![section],
    };
    let model = DiffVirtualModel::from((&layout, "branch", &HashSet::new()));
    let (extracted, rows): (ExtractedVirtualRange, Vec<VirtualListRow>) = VirtualRangePlan {
        layout: &model.virtual_layout,
        scroll_top: 5_000.0,
        viewport_height: 800.0,
        sticky_indices: &model.sticky_indices,
        pinned_indices: &[],
    }
    .into();

    assert!(rows.len() < 120);
    assert_eq!(extracted.active_sticky, Some(0));
    assert_eq!(
        extracted.range.total_height,
        500.0 * DIFF_LINE_HEIGHT + DIFF_FILE_HEADER_HEIGHT,
    );
}

#[test]
fn scroll_offset_resolves_the_active_file() {
    let mut first = DiffSection::new(Some("src/first.rs".to_string()), None);
    first.push(GitDiffRow::Line(0), false);
    let mut second = DiffSection::new(Some("src/second.rs".to_string()), None);
    second.push(GitDiffRow::Line(1), false);
    let layout = DiffLayout {
        sections: vec![first, second],
    };
    let model = DiffVirtualModel::from((&layout, "branch", &HashSet::new()));

    assert_eq!(model.file_at_offset(0.0).as_deref(), Some("src/first.rs"));
    assert_eq!(
        model
            .file_at_offset(DIFF_FILE_HEADER_HEIGHT + DIFF_LINE_HEIGHT + DIFF_SECTION_GAP)
            .as_deref(),
        Some("src/second.rs")
    );
}

#[test]
fn scroll_offset_without_diff_sections_has_no_active_file() {
    let layout = DiffLayout {
        sections: Vec::new(),
    };
    let model = DiffVirtualModel::from((&layout, "branch", &HashSet::new()));

    assert_eq!(model.file_at_offset(0.0), None);
}

#[test]
fn changed_diff_invalidates_viewed_and_expands_the_file() {
    let initial = DiffFixture::new("before");
    let unchanged = DiffFixture::new("before");
    let changed = DiffFixture::new("after");
    let key = "branch\0src/lib.rs".to_string();
    let mut viewed = ViewedFiles::default();
    let mut collapsed = HashSet::from([key.clone()]);
    if let Some(fp) = initial.fingerprint() {
        viewed.0.insert(key.clone(), fp);
    }

    viewed = ViewedFiles::from((viewed, "branch", &unchanged.layout, &mut collapsed));
    assert_eq!(viewed.0.get(&key).copied(), unchanged.fingerprint());
    assert!(collapsed.contains(&key));

    viewed = ViewedFiles::from((viewed, "branch", &changed.layout, &mut collapsed));
    assert_ne!(viewed.0.get(&key).copied(), changed.fingerprint());
    assert!(!collapsed.contains(&key));
}

#[test]
fn a_window_past_the_diff_clamps_to_the_last_section() {
    let mut section = DiffSection::new(Some("src/lib.rs".to_string()), None);
    section.push(GitDiffRow::Line(0), false);
    let layout = DiffLayout {
        sections: vec![section],
    };
    let model = DiffVirtualModel::from((&layout, "branch", &HashSet::new()));
    let range = VirtualRange::from((&model.virtual_layout, 10_000.0, 1.0));

    assert_eq!(range.start, 0);
    assert_eq!(range.end, 2);
}

struct DiffFixture {
    layout: DiffLayout,
}

impl DiffFixture {
    fn new(text: &str) -> Self {
        let lines = vec![
            DiffLine {
                kind: DiffKind::Hunk,
                old_no: None,
                new_no: None,
                hunk: None,
                spans: vec![StyledSpan {
                    text: "src/lib.rs".to_string(),
                    light_fg: [0; 3],
                    dark_fg: [0; 3],
                    bold: false,
                    italic: false,
                }],
            },
            DiffLine {
                kind: DiffKind::Add,
                old_no: None,
                new_no: Some(1),
                hunk: None,
                spans: vec![StyledSpan {
                    text: text.to_string(),
                    light_fg: [0; 3],
                    dark_fg: [0; 3],
                    bold: false,
                    italic: false,
                }],
            },
        ];
        let fingerprints = DiffFingerprints::of(&lines);
        Self {
            layout: DiffLayout::group(
                &lines,
                &[GitDiffRow::Line(0), GitDiffRow::Line(1)],
                &[],
                &fingerprints,
                false,
            ),
        }
    }

    fn fingerprint(&self) -> Option<DiffFingerprint> {
        self.layout.sections[0].fingerprint
    }
}
