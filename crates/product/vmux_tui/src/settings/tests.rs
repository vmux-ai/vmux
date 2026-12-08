use crate::render::HitMap;
use crate::theme::{Theme, ThemePreset};
use crate::world::Rect;
use serde_json::json;
use vmux_setting::state::{
    SettingsRenderField, SettingsRenderFieldId, SettingsRenderFieldKind, SettingsSection,
    SettingsUiState,
};

use super::*;

fn sample_state() -> SettingsUiState {
    SettingsUiState {
        query: String::new(),
        sections: vec![
            SettingsSection {
                id: "terminal".into(),
                title: "Terminal".into(),
                description: None,
                preview: None,
                search_text: "terminal color scheme".into(),
                fields: vec![SettingsRenderFieldId(0), SettingsRenderFieldId(1)],
            },
            SettingsSection {
                id: "shortcuts".into(),
                title: "Shortcuts".into(),
                description: None,
                preview: None,
                search_text: "shortcuts".into(),
                fields: vec![],
            },
        ],
        fields: vec![
            SettingsRenderField {
                path: "terminal.confirm_close".into(),
                label: "Confirm Close".into(),
                description: None,
                hint: Some("Ask before closing".into()),
                error: None,
                is_modified: false,
                default_display: None,
                min: None,
                max: None,
                unit: None,
                kind: SettingsRenderFieldKind::Toggle { value: true },
            },
            SettingsRenderField {
                path: "terminal.themes[0].color_scheme".into(),
                label: "Color Scheme".into(),
                description: None,
                hint: None,
                error: None,
                is_modified: false,
                default_display: None,
                min: None,
                max: None,
                unit: None,
                kind: SettingsRenderFieldKind::Text {
                    value: "catppuccin-mocha".into(),
                    placeholder: None,
                },
            },
        ],
        items: Vec::new(),
    }
}

#[test]
fn settings_modal_toggles_fields_cycles_color_scheme_and_lists_tui_shortcuts() {
    let state = sample_state();
    let mut modal = SettingsModal::open();
    let (_, close, _) = SettingsKeys(&mut modal).close_requested_on_key(b"\t", &state);
    assert!(!close);
    let (_, _, toggle) = SettingsKeys(&mut modal).close_requested_on_key(b"\r", &state);
    assert_eq!(
        toggle,
        Some(SettingsMutation::Update {
            path: "terminal.confirm_close".into(),
            value: json!(false),
        })
    );
    SettingsKeys(&mut modal).close_requested_on_key(b"j", &state);
    let (_, close_left, untouched) = SettingsKeys(&mut modal).close_requested_on_key(b"h", &state);
    assert!(!close_left);
    assert_eq!(untouched, None);
    assert_eq!(modal.focus, FocusColumn::Sections);
    SettingsKeys(&mut modal).close_requested_on_key(b"l", &state);
    assert_eq!(modal.focus, FocusColumn::Fields);
    let (_, _, activate) = SettingsKeys(&mut modal).close_requested_on_key(b"\r", &state);
    assert_eq!(activate, None);
    assert!(modal.adjusting);
    let (_, _, scheme) = SettingsKeys(&mut modal).close_requested_on_key(b"\x1b[C", &state);
    assert_eq!(
        scheme,
        Some(SettingsMutation::Update {
            path: "terminal.themes[0].color_scheme".into(),
            value: json!(ThemePreset::CatppuccinMocha.next().id()),
        })
    );
    let (_, close_esc, _) = SettingsKeys(&mut modal).close_requested_on_key(b"\x1b", &state);
    assert!(!close_esc);
    assert!(!modal.adjusting);
    SettingsKeys(&mut modal).close_requested_on_key(b"j", &state);
    assert_eq!(modal.section_index, 1);
    let mut out = String::new();
    let mut hits = HitMap::default();
    SettingsRenderer(&modal).draw(
        &mut out,
        Rect {
            x: 1,
            y: 1,
            w: 80,
            h: 24,
        },
        &state,
        Theme::new(ThemePreset::CatppuccinMocha, false),
        &mut hits,
    );
    assert!(out.contains("TUI Controls"));
    assert!(out.contains("Ctrl+b → ,"));
    assert!(out.contains("Ctrl+b → e"));
    assert!(!out.contains("Confirm Close"));
    SettingsKeys(&mut modal).close_requested_on_key(b"k", &state);
    assert_eq!(modal.section_index, 0);
    assert_eq!(modal.row_index, 1);
}

#[test]
fn settings_path_fields_keep_label_visible_and_open_path_picker_on_enter() {
    let state = SettingsUiState {
        query: String::new(),
        sections: vec![SettingsSection {
            id: "other".into(),
            title: "Other".into(),
            description: None,
            preview: None,
            search_text: "projects path".into(),
            fields: vec![SettingsRenderFieldId(0)],
        }],
        fields: vec![SettingsRenderField {
            path: "projects[0].path".into(),
            label: "Path".into(),
            description: None,
            hint: None,
            error: None,
            is_modified: false,
            default_display: None,
            min: None,
            max: None,
            unit: None,
            kind: SettingsRenderFieldKind::Text {
                value: "/Users/example/.vmux/projects/github.com/vmux-ai/vmux-cloud/crates".into(),
                placeholder: None,
            },
        }],
        items: Vec::new(),
    };
    let mut modal = SettingsModal::open();
    SettingsKeys(&mut modal).close_requested_on_key(b"\t", &state);
    let (_, _, mutation) = SettingsKeys(&mut modal).close_requested_on_key(b"\r", &state);
    assert_eq!(
        mutation,
        Some(SettingsMutation::OpenPathPicker {
            path: "projects[0].path".into(),
            current: "/Users/example/.vmux/projects/github.com/vmux-ai/vmux-cloud/crates".into(),
        })
    );
    let mut out = String::new();
    let mut hits = HitMap::default();
    SettingsRenderer(&modal).draw(
        &mut out,
        Rect {
            x: 1,
            y: 1,
            w: 76,
            h: 16,
        },
        &state,
        Theme::new(ThemePreset::CatppuccinMocha, false),
        &mut hits,
    );
    assert!(out.contains("Path"));
    assert!(out.contains("vmux-cloud/crates"));
    assert!(out.contains("▸"));
}

#[test]
fn settings_modal_keeps_border_aligned_with_fluent_bidi_isolates() {
    assert_eq!(Theme::display_width("Item \u{2068}1\u{2069}"), 6);
    let theme = Theme::new(ThemePreset::CatppuccinMocha, false);
    let row = theme.header_row("  Item \u{2068}1\u{2069}", 20);
    assert_eq!(Theme::display_width(&row), 20);
    let visible: String = row
        .chars()
        .filter(|ch| !matches!(ch, '\u{2068}' | '\u{2069}'))
        .collect();
    assert_eq!(visible.len(), 20);
}

#[test]
fn settings_number_adjust_transitions_to_text_typing_and_supports_ctrl_u_clear() {
    let state = SettingsUiState {
        query: String::new(),
        sections: vec![SettingsSection {
            id: "layout".into(),
            title: "Layout".into(),
            description: None,
            preview: None,
            search_text: "layout width".into(),
            fields: vec![SettingsRenderFieldId(0)],
        }],
        fields: vec![SettingsRenderField {
            path: "layout.side_sheet.width".into(),
            label: "Width".into(),
            description: None,
            hint: None,
            error: None,
            is_modified: false,
            default_display: None,
            min: None,
            max: None,
            unit: None,
            kind: SettingsRenderFieldKind::Number {
                value: "268.0".into(),
                step: 1.0,
            },
        }],
        items: Vec::new(),
    };
    let mut modal = SettingsModal::open();
    SettingsKeys(&mut modal).close_requested_on_key(b"\t", &state);
    SettingsKeys(&mut modal).close_requested_on_key(b"\r", &state);
    assert!(modal.adjusting);
    SettingsKeys(&mut modal).close_requested_on_key(b"3", &state);
    assert!(!modal.adjusting);
    SettingsKeys(&mut modal).close_requested_on_key(b"2", &state);
    SettingsKeys(&mut modal).close_requested_on_key(b"0", &state);
    let (_, _, edit) = SettingsKeys(&mut modal).close_requested_on_key(b"\r", &state);
    assert_eq!(
        edit,
        Some(SettingsMutation::Edit {
            path: "layout.side_sheet.width".into(),
            draft: "320".into(),
        })
    );

    SettingsKeys(&mut modal).close_requested_on_key(b"e", &state);
    SettingsKeys(&mut modal).close_requested_on_key(b"\x15", &state);
    SettingsKeys(&mut modal).close_requested_on_key(b"1", &state);
    SettingsKeys(&mut modal).close_requested_on_key(b"8", &state);
    SettingsKeys(&mut modal).close_requested_on_key(b"0", &state);
    let (_, _, cleared) = SettingsKeys(&mut modal).close_requested_on_key(b"\r", &state);
    assert_eq!(
        cleared,
        Some(SettingsMutation::Edit {
            path: "layout.side_sheet.width".into(),
            draft: "180".into(),
        })
    );
}

#[test]
fn settings_modal_handles_multibyte_chunks_and_consumes_csi_in_edit_and_search() {
    let state = sample_state();
    let mut modal = SettingsModal::open();
    let (consumed, close, _) = SettingsKeys(&mut modal).close_requested_on_key(b"jj", &state);
    assert_eq!((consumed, close), (1, false));
    assert_eq!(modal.section_index, 1);

    let (consumed_csi, close_csi, _) =
        SettingsKeys(&mut modal).close_requested_on_key(b"\x1b[5~", &state);
    assert_eq!((consumed_csi, close_csi), (4, false));

    let (consumed_slash, _, _) = SettingsKeys(&mut modal).close_requested_on_key(b"/ab", &state);
    assert_eq!(consumed_slash, 1);
    assert!(modal.searching);
    let (consumed_arrow, _, _) = SettingsKeys(&mut modal).close_requested_on_key(b"\x1b[D", &state);
    assert_eq!(consumed_arrow, 3);
    assert!(modal.searching);
    assert_eq!(modal.search_query, "");
    SettingsKeys(&mut modal).close_requested_on_key(b"ab", &state);
    let (consumed_bs, _, _) = SettingsKeys(&mut modal).close_requested_on_key(b"\x7f!", &state);
    assert_eq!(consumed_bs, 1);
    assert_eq!(modal.search_query, "");
    let (consumed_enter, _, _) = SettingsKeys(&mut modal).close_requested_on_key(b"\r!", &state);
    assert_eq!(consumed_enter, 1);
    assert!(!modal.searching);

    modal.editing = Some(("terminal.font".into(), "mono".into()));
    let (consumed_edit_arrow, _, _) =
        SettingsKeys(&mut modal).close_requested_on_key(b"\x1b[D", &state);
    assert_eq!(consumed_edit_arrow, 3);
    assert_eq!(
        modal.editing.as_ref().map(|(_, draft)| draft.as_str()),
        Some("mono")
    );
    let (consumed_edit_bs, _, _) =
        SettingsKeys(&mut modal).close_requested_on_key(b"\x7f\x7f", &state);
    assert_eq!(consumed_edit_bs, 1);
    assert_eq!(
        modal.editing.as_ref().map(|(_, draft)| draft.as_str()),
        Some("mon")
    );
    let (consumed_edit_enter, _, edit) =
        SettingsKeys(&mut modal).close_requested_on_key(b"\r\n", &state);
    assert_eq!(consumed_edit_enter, 1);
    assert_eq!(
        edit,
        Some(SettingsMutation::Edit {
            path: "terminal.font".into(),
            draft: "mon".into(),
        })
    );
}
