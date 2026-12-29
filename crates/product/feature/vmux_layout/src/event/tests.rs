use rkyv::rancor;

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
fn layout_geometry_deserializes_with_expected_defaults() {
    let geometry: LayoutGeometry = serde_json::from_str("{}").unwrap();
    assert_eq!(geometry.header_height, HEADER_HEIGHT_PX);
    assert_eq!(geometry.side_sheet_width, 280.0);
    assert_eq!(geometry.side_sheet_content_width, 280.0);
    assert_eq!(geometry.pane_gap, SIDE_SHEET_GAP_PX);
    assert_eq!(geometry.window_pad_right, WINDOW_PAD_PX);
    assert_eq!(geometry.window_pad_bottom, WINDOW_PAD_PX);
    assert_eq!(geometry.window_pad_top, 0.0);
    assert_eq!(geometry.window_pad_left, 0.0);
}

#[test]
fn update_ready_event_rkyv_round_trips() {
    let evt = UpdateReady {
        version: "v9.9.9".to_string(),
    };
    let bytes = rkyv::to_bytes::<rancor::Error>(&evt).unwrap();
    let back = rkyv::from_bytes::<UpdateReady, rancor::Error>(&bytes).unwrap();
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
    let bytes = rkyv::to_bytes::<rancor::Error>(&evt).unwrap();
    let back = rkyv::from_bytes::<UpdateProgress, rancor::Error>(&bytes).unwrap();
    assert_eq!(back.version, "0.0.20");
    assert_eq!(back.downloaded, 42);
    assert_eq!(back.total, 100);
    assert!(!back.installing);
}
