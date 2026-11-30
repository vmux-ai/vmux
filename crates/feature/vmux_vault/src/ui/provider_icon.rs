#![allow(non_snake_case)]

use crate::state::VaultConnectionProvider;
use dioxus::prelude::*;

#[component]
pub(super) fn ProviderIcon(
    provider: VaultConnectionProvider,
    #[props(default)] large: bool,
) -> Element {
    let class = if large {
        "h-8 w-8 shrink-0"
    } else {
        "h-5 w-5 shrink-0"
    };
    match provider {
        VaultConnectionProvider::Github => rsx! {
            svg { class, view_box: "0 0 24 24", fill: "currentColor",
                path { d: "M12 .7a11.3 11.3 0 0 0-3.57 22.02c.57.1.78-.25.78-.55v-2.16c-3.18.69-3.85-1.35-3.85-1.35-.52-1.32-1.27-1.67-1.27-1.67-1.04-.71.08-.7.08-.7 1.15.08 1.75 1.18 1.75 1.18 1.02 1.75 2.68 1.24 3.33.95.1-.74.4-1.24.73-1.53-2.54-.29-5.21-1.27-5.21-5.65 0-1.25.45-2.27 1.18-3.07-.12-.29-.51-1.45.11-3.03 0 0 .96-.31 3.11 1.17A10.8 10.8 0 0 1 12 5.93c.96 0 1.92.13 2.82.38 2.15-1.48 3.11-1.17 3.11-1.17.62 1.58.23 2.74.11 3.03.73.8 1.18 1.82 1.18 3.07 0 4.39-2.68 5.35-5.23 5.64.41.36.78 1.06.78 2.14v3.15c0 .3.21.66.79.55A11.3 11.3 0 0 0 12 .7Z" }
            }
        },
        VaultConnectionProvider::GoogleDrive => rsx! {
            svg { class, view_box: "0 0 24 24", fill: "none",
                path { d: "M8.1 3h7.8l4 7h-7.8Z", fill: "#fbbc04" }
                path { d: "m8.1 3 4 7-4.1 7H4Z", fill: "#34a853" }
                path { d: "M8 17h8l3.9-7h-7.8Z", fill: "#4285f4" }
            }
        },
        VaultConnectionProvider::Dropbox => rsx! {
            svg { class: "{class} text-[#0061ff]", view_box: "0 0 24 24", fill: "currentColor",
                path { d: "m6.5 3.5 5.5 3.4-5.5 3.5L1 6.9Zm11 0L23 6.9l-5.5 3.5L12 6.9Zm-11 8L12 15l-5.5 3.4L1 15Zm11 0L23 15l-5.5 3.4L12 15ZM6.6 19.6l5.4-3.4 5.4 3.4L12 23Z" }
            }
        },
        VaultConnectionProvider::OneDrive => rsx! {
            svg { class: "{class} text-[#0078d4]", view_box: "0 0 24 24", fill: "currentColor",
                path { d: "M9.3 7.3A6 6 0 0 1 19.8 11a4.5 4.5 0 0 1-.3 9H6a5 5 0 0 1-.6-10A5.8 5.8 0 0 1 9.3 7.3Z" }
            }
        },
    }
}
