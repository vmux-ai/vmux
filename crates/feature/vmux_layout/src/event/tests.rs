use super::*;

#[test]
fn a_web_address_is_its_host_and_the_page_name() {
    let parts = AddressParts::web("https://github.com/vmux-ai/vmux/pull/412", "Add a pill");
    assert_eq!(parts.origin, "github.com");
    assert_eq!(parts.rest, "Add a pill");
}

#[test]
fn an_untitled_web_address_is_its_host_alone() {
    let parts = AddressParts::web("https://github.com/vmux-ai/vmux", "  ");
    assert_eq!(parts.origin, "github.com");
    assert_eq!(parts.rest, "");
}

#[test]
fn an_address_with_no_host_stands_alone() {
    let parts = AddressParts::web("about:blank", "");
    assert_eq!(parts.origin, "");
    assert_eq!(parts.rest, "about:blank");
}

#[test]
fn an_internal_page_is_shown_whole_and_unpilled() {
    let parts = AddressParts::internal("vmux://terminal/");
    assert_eq!(parts.origin, "");
    assert_eq!(parts.rest, "vmux://terminal");
}

#[test]
fn an_internal_page_decodes_escaped_path_segments_for_display() {
    let parts = AddressParts::internal("vmux://simulator/ios/27.0/iPhone%2018%20Pro");
    assert_eq!(parts.origin, "");
    assert_eq!(parts.rest, "vmux://simulator/ios/27.0/iPhone 18 Pro");
}

#[test]
fn a_file_in_a_checkout_is_shown_against_its_repository_and_branch() {
    let parts = AddressParts::in_repo(
        Path::new("/w/.worktrees/lsp/client/crates/app/main.rs"),
        Path::new("/w/.worktrees/lsp/client"),
        "vmux",
        "lsp-bidirectional",
    );
    assert_eq!(parts.origin, "vmux@lsp-bidirectional");
    assert_eq!(parts.rest, "crates/app/main.rs");
}

#[test]
fn a_checkout_on_no_branch_is_shown_as_the_repository_alone() {
    let parts = AddressParts::in_repo(Path::new("/w/a.rs"), Path::new("/w"), "vmux", "");
    assert_eq!(parts.origin, "vmux");
    assert_eq!(parts.rest, "a.rs");
}

#[test]
fn a_file_outside_any_checkout_is_shown_against_home() {
    let parts = AddressParts::on_disk(
        Path::new("/Users/me/Downloads/a.txt"),
        Path::new("/Users/me"),
    );
    assert_eq!(parts.origin, "~");
    assert_eq!(parts.rest, "Downloads/a.txt");
}

#[test]
fn a_file_outside_home_is_shown_against_the_filesystem() {
    let parts = AddressParts::on_disk(Path::new("/usr/local/bin/vmux"), Path::new("/Users/me"));
    assert_eq!(parts.origin, "/");
    assert_eq!(parts.rest, "usr/local/bin/vmux");
}

#[test]
fn main_cef_left_includes_side_sheet_gap_when_open() {
    let open = LayoutGeometry {
        side_sheet_open: true,
        side_sheet_width: 280.0,
        pane_gap: 8.0,
        ..Default::default()
    };
    let closed = LayoutGeometry {
        side_sheet_open: false,
        side_sheet_width: 280.0,
        pane_gap: 8.0,
        ..Default::default()
    };

    assert_eq!(open.main_cef_left(), 288.0);
    assert_eq!(closed.main_cef_left(), 0.0);
}

#[test]
fn main_cef_left_includes_effective_window_left_padding() {
    let closed = LayoutGeometry {
        side_sheet_open: false,
        window_pad_left: 16.0,
        ..Default::default()
    };
    let open = LayoutGeometry {
        side_sheet_open: true,
        side_sheet_width: 280.0,
        pane_gap: 8.0,
        window_pad_left: 16.0,
        ..Default::default()
    };

    assert_eq!(closed.main_cef_left(), 16.0);
    assert_eq!(open.main_cef_left(), 304.0);
}

#[test]
fn tab_row_pad_left_leaves_room_for_traffic_lights_only_when_header_overlaps_them() {
    let without_side_sheet = LayoutGeometry {
        side_sheet_open: false,
        ..Default::default()
    };
    let with_side_sheet = LayoutGeometry {
        side_sheet_open: true,
        side_sheet_width: 280.0,
        pane_gap: 8.0,
        ..Default::default()
    };

    assert_eq!(without_side_sheet.tab_row_pad_left(), TRAFFIC_LIGHTS_PAD_PX);
    assert_eq!(with_side_sheet.tab_row_pad_left(), 8.0);
}

#[test]
fn tab_row_pad_left_subtracts_left_inset_from_traffic_lights_clearance() {
    let shifted = LayoutGeometry {
        side_sheet_open: false,
        window_pad_left: 24.0,
        ..Default::default()
    };

    assert_eq!(shifted.tab_row_pad_left(), TRAFFIC_LIGHTS_PAD_PX - 24.0);
}

#[test]
fn header_insets_prefer_explicit_values_and_otherwise_fall_back_to_window_geometry() {
    let fallback = LayoutGeometry {
        side_sheet_open: true,
        side_sheet_width: 240.0,
        pane_gap: 8.0,
        window_pad_left: 12.0,
        window_pad_top: 10.0,
        window_pad_right: 14.0,
        ..Default::default()
    };
    let explicit = LayoutGeometry {
        header_left: Some(20.0),
        header_top: Some(4.0),
        header_right: Some(6.0),
        ..fallback
    };

    assert_eq!(fallback.header_left(), 260.0);
    assert_eq!(fallback.header_top(), 10.0);
    assert_eq!(fallback.header_right(), 14.0);
    assert_eq!(explicit.header_left(), 20.0);
    assert_eq!(explicit.header_top(), 4.0);
    assert_eq!(explicit.header_right(), 6.0);
}

#[test]
fn header_visibility_matches_header_open() {
    let open = LayoutGeometry {
        header_open: true,
        ..Default::default()
    };
    let closed = LayoutGeometry {
        header_open: false,
        side_sheet_open: true,
        ..Default::default()
    };

    assert!(open.header_visible());
    assert!(!closed.header_visible());
}

#[test]
fn tab_drop_placement_stays_relative_when_the_source_is_removed() {
    assert_eq!(TabDropPlacement::Before.destination(0, 2, 3), 1);
    assert_eq!(TabDropPlacement::After.destination(2, 0, 3), 1);
    assert_eq!(TabDropPlacement::Before.destination(2, 0, 3), 0);
    assert_eq!(TabDropPlacement::After.destination(0, 2, 3), 2);
}

#[test]
fn update_ready_event_rkyv_round_trips() {
    let evt = UpdateReady {
        version: "v9.9.9".to_string(),
    };
    let bytes = rkyv::to_bytes::<rkyv::rancor::Error>(&evt).unwrap();
    let back = rkyv::from_bytes::<UpdateReady, rkyv::rancor::Error>(&bytes).unwrap();
    assert_eq!(back.version, "v9.9.9");
}

#[test]
fn update_progress_event_rkyv_round_trips() {
    let evt = UpdateProgress {
        version: "0.0.20".to_string(),
        downloaded: 42,
        total: 100,
        installing: false,
    };
    let bytes = rkyv::to_bytes::<rkyv::rancor::Error>(&evt).unwrap();
    let back = rkyv::from_bytes::<UpdateProgress, rkyv::rancor::Error>(&bytes).unwrap();
    assert_eq!(back.version, "0.0.20");
    assert_eq!(back.downloaded, 42);
    assert_eq!(back.total, 100);
    assert!(!back.installing);
}
