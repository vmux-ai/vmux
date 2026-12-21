pub use language_icon::LanguageIconPath;
pub use vmux_i18n as i18n;

#[cfg(feature = "product")]
pub mod agent_accent;
pub mod agent_icon;
pub mod agent_logo;
pub mod animation;

pub mod dom;

pub mod cn;

pub mod clipboard;
pub mod demo;

#[cfg(all(ui, feature = "product"))]
pub mod directory;

pub mod diff;
mod driver;
pub mod favicon;

pub mod file_icon;

pub mod focus;
pub mod format;

pub mod icon;
pub mod motion;

pub mod ime;
#[cfg(feature = "product")]
pub mod matrix_rain;

#[cfg(feature = "nav")]
pub mod nav;
pub mod navigation;
#[cfg(feature = "widgets")]
pub mod widgets;

#[cfg(feature = "product")]
pub mod prompt_ghost;
#[cfg(feature = "product")]
pub mod prompt_recall;

pub mod theme;

mod listener_guard;

pub mod transport;

#[cfg(ui)]
pub mod key_stroke;

pub mod language_icon;

pub mod hooks;

pub mod back;

pub mod components;

pub mod platform;

#[cfg(ui)]
pub mod media;

pub mod script;
pub mod scroll;
#[cfg(feature = "syntax")]
pub mod syntax;

#[cfg(ui)]
pub mod text_run;

pub mod primitives;

pub mod dioxus_ext {
    pub use crate::primitives::Attributes;
}
