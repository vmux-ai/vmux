pub(crate) struct EditorPicker;

impl EditorPicker {
    pub(crate) const ENCODING: &str = "browser_open_encoding";
    pub(crate) const ENCODING_REOPEN: &str = "browser_open_reopen_with_encoding";
    pub(crate) const ENCODING_SAVE: &str = "browser_open_save_with_encoding";
    pub(crate) const GOTO_LINE: &str = "browser_open_goto_line";
    pub(crate) const INDENT: &str = "browser_open_indentation";
    pub(crate) const LINE_ENDING: &str = "browser_open_line_ending";
}

#[derive(Clone, Copy)]
pub(crate) struct EditorPickerId<'a>(pub(crate) &'a str);

impl From<EditorPickerId<'_>> for bool {
    fn from(picker: EditorPickerId<'_>) -> Self {
        matches!(
            picker.0,
            EditorPicker::ENCODING
                | EditorPicker::ENCODING_REOPEN
                | EditorPicker::ENCODING_SAVE
                | EditorPicker::GOTO_LINE
                | EditorPicker::INDENT
                | EditorPicker::LINE_ENDING
        )
    }
}
