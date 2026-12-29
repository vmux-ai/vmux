use dioxus::prelude::*;
use vmux_contract::event::{
    CommandBarPicker, FileEncoding, FileIndent, FileLineEnding, FileStatusPickerOpen, FileViewMode,
};
use vmux_ui::hooks::send;
use vmux_ui::i18n::{TranslationValue, translate, translate_with};

use super::Mode;
use crate::picker::EditorPicker;

#[component]
pub(super) fn FileStatusInfo(
    scope: FileStatusScope,
    line: u32,
    col: u32,
    indent: FileIndent,
    line_ending: FileLineEnding,
    encoding: FileEncoding,
    language: String,
) -> Element {
    let position = translate_with(
        "editor-status-position",
        &[
            ("line", TranslationValue::Number(i64::from(line))),
            ("col", TranslationValue::Number(i64::from(col))),
        ],
    );
    let eol = match line_ending {
        FileLineEnding::Crlf => "CRLF",
        FileLineEnding::Lf => "LF",
    };
    let shows_caret = scope.shows_anything()
        && !(scope.mode == Mode::Text && scope.view == FileViewMode::Diff && scope.has_diff);
    let shows_indent = shows_caret && !scope.reading_note();
    let indent_label = translate_with(
        match indent.spaces {
            true => "editor-status-spaces",
            false => "editor-status-tabs",
        },
        &[("width", TranslationValue::Number(i64::from(indent.width)))],
    );
    rsx! {
        if shows_caret {
            StatusItemButton {
                label: position,
                title: translate("editor-status-goto-title"),
                extra: "tabular-nums",
                picker: CommandBarPicker::new(EditorPicker::GOTO_LINE),
            }
        }
        if shows_indent {
            StatusItemButton {
                label: indent_label,
                title: translate("editor-status-indent-title"),
                extra: "",
                picker: CommandBarPicker::new(EditorPicker::INDENT),
            }
        }
        StatusItemButton {
            label: encoding.to_string(),
            title: translate("editor-status-encoding-title"),
            extra: "",
            picker: CommandBarPicker::new(EditorPicker::ENCODING),
        }
        StatusItemButton {
            label: eol.to_string(),
            title: translate("editor-status-eol-title"),
            extra: "",
            picker: CommandBarPicker::new(EditorPicker::LINE_ENDING),
        }
        if !language.is_empty() {
            span { class: "shrink-0", "{language}" }
        }
    }
}

#[component]
fn StatusItemButton(
    label: String,
    title: String,
    extra: String,
    picker: CommandBarPicker,
) -> Element {
    rsx! {
        button {
            class: "shrink-0 rounded px-1 py-0.5 transition-colors hover:bg-foreground/[0.10] hover:text-foreground {extra}",
            title,
            onclick: move |_| {
                let _ = send(&FileStatusPickerOpen::from(picker.clone()));
            },
            "{label}"
        }
    }
}

#[component]
pub(super) fn EncodingRecovery() -> Element {
    rsx! {
        button {
            class: "shrink-0 rounded-md bg-foreground/10 px-3 py-1 font-sans text-xs font-medium text-foreground transition-colors hover:bg-foreground/20",
            onclick: move |_| {
                let _ = send(&FileStatusPickerOpen::from(CommandBarPicker::new(EditorPicker::ENCODING_REOPEN)));
            },
            {translate("editor-status-encoding-reopen")}
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct FileStatusScope {
    mode: Mode,
    view: FileViewMode,
    markdown: bool,
    has_diff: bool,
}

impl FileStatusScope {
    pub(super) fn new(mode: Mode, view: FileViewMode, markdown: bool, has_diff: bool) -> Self {
        Self {
            mode,
            view,
            markdown,
            has_diff,
        }
    }

    pub(super) fn reading_note(self) -> bool {
        self.mode == Mode::Text && self.view == FileViewMode::Note && self.markdown
    }

    pub(super) fn shows_anything(self) -> bool {
        self.mode == Mode::Text
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dioxus::core::VirtualDom;
    use vmux_api::media::MediaKind;

    impl FileStatusScope {
        fn text(view: FileViewMode, markdown: bool, has_diff: bool) -> Self {
            Self {
                mode: Mode::Text,
                view,
                markdown,
                has_diff,
            }
        }
    }

    fn render_status(scope: FileStatusScope) -> String {
        let mut dom = VirtualDom::new_with_props(
            FileStatusInfo,
            FileStatusInfoProps {
                scope,
                line: 1,
                col: 1,
                indent: FileIndent {
                    spaces: true,
                    width: 4,
                },
                line_ending: FileLineEnding::Lf,
                encoding: FileEncoding::Utf8,
                language: "Rust".to_string(),
            },
        );
        dom.rebuild_in_place();
        dioxus_ssr::render(&dom)
    }

    #[test]
    fn a_view_with_no_text_buffer_offers_none_of_the_group() {
        let goto_title = translate("editor-status-goto-title");
        let indent_title = translate("editor-status-indent-title");
        for mode in [Mode::Dir, Mode::Media(MediaKind::Image)] {
            let scope = FileStatusScope {
                mode,
                view: FileViewMode::Editor,
                markdown: false,
                has_diff: false,
            };
            let html = render_status(scope);

            assert!(!scope.shows_anything());
            assert!(!html.contains(&goto_title));
            assert!(!html.contains(&indent_title));
        }
    }

    #[test]
    fn the_source_editor_answers_every_item() {
        let scope = FileStatusScope::text(FileViewMode::Editor, false, false);
        let html = render_status(scope);

        assert!(scope.shows_anything());
        assert!(html.contains(&translate("editor-status-goto-title")));
        assert!(html.contains(&translate("editor-status-indent-title")));
    }

    #[test]
    fn a_rendered_note_keeps_the_caret_and_drops_the_indent() {
        let goto_title = translate("editor-status-goto-title");
        let indent_title = translate("editor-status-indent-title");
        let html = render_status(FileStatusScope::text(FileViewMode::Note, true, false));

        assert!(html.contains(&goto_title));
        assert!(!html.contains(&indent_title));
        assert!(
            render_status(FileStatusScope::text(FileViewMode::Note, false, false))
                .contains(&indent_title),
            "a non-markdown file shows the source editor whatever the shared view mode says"
        );
    }

    #[test]
    fn a_diff_drops_the_caret_and_the_indent_but_still_describes_the_file() {
        let goto_title = translate("editor-status-goto-title");
        let indent_title = translate("editor-status-indent-title");
        let scope = FileStatusScope::text(FileViewMode::Diff, false, true);
        let html = render_status(scope);

        assert!(scope.shows_anything());
        assert!(!html.contains(&goto_title));
        assert!(!html.contains(&indent_title));
        assert!(
            render_status(FileStatusScope::text(FileViewMode::Diff, false, false))
                .contains(&goto_title),
            "a file with nothing to diff falls back to the editor, caret and all"
        );
    }
}
