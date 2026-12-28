pub use vmux_api::space;
pub use vmux_api::team;
pub use vmux_api::{
    AnsiPalette, CursorShape, CursorStyle, FLAG_BLINK, FLAG_BOLD, FLAG_DASHED_UNDERLINE, FLAG_DIM,
    FLAG_DOTTED_UNDERLINE, FLAG_DOUBLE_UNDERLINE, FLAG_HIDDEN, FLAG_INVERSE, FLAG_ITALIC,
    FLAG_STRIKETHROUGH, FLAG_UNDERCURL, FLAG_UNDERLINE, LinkRange, MOD_ALT, MOD_CTRL, MOD_SHIFT,
    MOD_SUPER, RgbColor, TermColor, TermCursor, TermLine, TermSelectionRange, TermSpan,
    TermViewportPatch, command_bar::CommandBarPicker,
};

pub use config::*;
pub use editor::*;
pub use explorer::*;
pub use file_ui_state::*;
pub use lsp::*;
pub use note::*;
pub use page::*;
pub use terminal::*;

mod config;
mod editor;
mod explorer;
mod file_ui_state;
mod lsp;
mod note;
mod page;
mod terminal;

#[cfg(test)]
mod tests;
