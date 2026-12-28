pub use app::{App, Route};

pub mod app;
pub mod demos;
pub mod feature_catalog;
pub mod features;
pub(crate) mod generated {
    include!(concat!(env!("OUT_DIR"), "/generated_catalog.rs"));
}
pub mod hooks;
pub mod i18n;
pub mod icons;
pub mod landing;
pub mod layout_guide;
pub mod legal;
pub mod lightbox;
pub mod live_components;
pub mod markdown;
pub mod mdx;
pub mod products;
pub mod sdk;
pub mod seo;
pub mod sidebar;
pub mod site;
pub mod theme;
pub mod ui_catalog;
pub mod use_cases;
pub mod video_hooks;
pub mod video_player;
pub mod web_host;
