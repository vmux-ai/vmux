use dioxus::prelude::*;

const DEFAULT_ICON: &[&str] = &[
    "M14 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V8z",
    "M14 2v6h6",
    "M16 13H8",
    "M16 17H8",
];

const ICONS: &[(&str, &[&str])] = &[
    (
        "getting-things-done",
        &[
            "M12 3l1.9 4.6L18.5 9.5l-4.6 1.9L12 16l-1.9-4.6L5.5 9.5l4.6-1.9z",
            "M5 17l.8 2 .2.5 2 .8-2 .8-.2.5-.8 2-.8-2-.2-.5-2-.8 2-.8.2-.5z",
        ],
    ),
    (
        "book-a-flight",
        &[
            "M17.8 19.2L16 11l3.5-3.5C21 6 21.5 4 21 3c-1-.5-3 0-4.5 1.5L13 8 4.8 6.2c-.5-.1-.9.1-1.1.5l-.3.5c-.2.5-.1 1 .3 1.3L9 12l-2 3H4l-1 1 3 2 2 3 1-1v-3l3-2 3.5 5.3c.3.4.8.5 1.3.3l.5-.2c.4-.3.6-.7.5-1.2z",
        ],
    ),
    (
        "shopping",
        &[
            "M6 2L3 6v14a2 2 0 0 0 2 2h14a2 2 0 0 0 2-2V6l-3-4z",
            "M3 6h18",
            "M16 10a4 4 0 0 1-8 0",
        ],
    ),
    (
        "cooking",
        &[
            "M3 2v7c0 1.1.9 2 2 2h4a2 2 0 0 0 2-2V2",
            "M7 2v20",
            "M21 15V2a5 5 0 0 0-5 5v6c0 1.1.9 2 2 2h3v7",
        ],
    ),
    (
        "make-a-pr",
        &[
            "M18 18a3 3 0 1 0 0-6 3 3 0 0 0 0 6z",
            "M6 9a3 3 0 1 0 0-6 3 3 0 0 0 0 6z",
            "M13 6h3a2 2 0 0 1 2 2v4",
            "M6 9v12",
        ],
    ),
    (
        "layout",
        &[
            "M3 3h7v7H3z",
            "M14 3h7v7h-7z",
            "M14 14h7v7h-7z",
            "M3 14h7v7H3z",
        ],
    ),
    (
        "workspace",
        &["M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v9a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z"],
    ),
    (
        "browser",
        &[
            "M12 22a10 10 0 1 0 0-20 10 10 0 0 0 0 20z",
            "M2 12h20",
            "M12 2a15.3 15.3 0 0 1 4 10 15.3 15.3 0 0 1-4 10 15.3 15.3 0 0 1-4-10 15.3 15.3 0 0 1 4-10z",
        ],
    ),
    (
        "bookmarks",
        &["M19 21l-7-5-7 5V5a2 2 0 0 1 2-2h10a2 2 0 0 1 2 2z"],
    ),
    (
        "knowledge",
        &[
            "M2 3h6a4 4 0 0 1 4 4v14a3 3 0 0 0-3-3H2z",
            "M22 3h-6a4 4 0 0 0-4 4v14a3 3 0 0 1 3-3h7z",
        ],
    ),
    (
        "agents",
        &[
            "M12 8V4H8",
            "M4 8h16a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H4a2 2 0 0 1-2-2v-8a2 2 0 0 1 2-2z",
            "M9 13v2",
            "M15 13v2",
        ],
    ),
    ("code-and-git", &["M16 18l6-6-6-6", "M8 6l-6 6 6 6"]),
    ("terminal", &["M4 17l6-6-6-6", "M12 19h8"]),
    (
        "containers",
        &[
            "M21 16V8a2 2 0 0 0-1-1.73l-7-4a2 2 0 0 0-2 0l-7 4A2 2 0 0 0 3 8v8a2 2 0 0 0 1 1.73l7 4a2 2 0 0 0 2 0l7-4A2 2 0 0 0 21 16z",
            "M3.3 7L12 12l8.7-5",
            "M12 22V12",
        ],
    ),
    (
        "remote",
        &[
            "M7 2h10a2 2 0 0 1 2 2v16a2 2 0 0 1-2 2H7a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2z",
            "M12 18h.01",
        ],
    ),
    (
        "features",
        &[
            "M4 15s1-1 4-1 5 2 8 2 4-1 4-1V3s-1 1-4 1-5-2-8-2-4 1-4 1z",
            "M4 22v-7",
        ],
    ),
    (
        "getting-started",
        &[
            "M4.5 16.5c-1.5 1.26-2 5-2 5s3.74-.5 5-2c.71-.84.7-2.13-.09-2.91a2.18 2.18 0 0 0-2.91-.09z",
            "M12 15l-3-3a22 22 0 0 1 2-3.95A12.88 12.88 0 0 1 22 2c0 2.72-.78 7.5-6 11a22.35 22.35 0 0 1-4 2z",
        ],
    ),
    (
        "architecture",
        &[
            "M12 2L2 7l10 5 10-5-10-5z",
            "M2 17l10 5 10-5",
            "M2 12l10 5 10-5",
        ],
    ),
    (
        "feature-development",
        &[
            "M14.7 6.3a1 1 0 0 0 0 1.4l1.6 1.6a1 1 0 0 0 1.4 0l3.77-3.77a6 6 0 0 1-7.94 7.94l-6.91 6.91a2.12 2.12 0 0 1-3-3l6.91-6.91a6 6 0 0 1 7.94-7.94l-3.76 3.76z",
        ],
    ),
    (
        "validation-and-release",
        &[
            "M12 22s8-4 8-10V5l-8-3-8 3v7c0 6 8 10 8 10z",
            "M9 12l2 2 4-4",
        ],
    ),
    (
        "customization",
        &[
            "M4 21v-7",
            "M4 10V3",
            "M12 21v-9",
            "M12 8V3",
            "M20 21v-5",
            "M20 12V3",
            "M1 14h6",
            "M9 8h6",
            "M17 16h6",
        ],
    ),
    (
        "framework",
        &[
            "M12 22a10 10 0 1 0 0-20 10 10 0 0 0 0 20z",
            "M16.24 7.76l-2.12 6.36-6.36 2.12 2.12-6.36 6.36-2.12z",
        ],
    ),
    ("framework-quickstart", &["M13 2L3 14h9l-1 8 10-12h-9l1-8z"]),
    (
        "framework-examples",
        &[
            "M3 3h7v7H3z",
            "M14 3h7v7h-7z",
            "M14 14h7v7h-7z",
            "M3 14h7v7H3z",
        ],
    ),
    (
        "framework-core-concepts",
        &[
            "M4 4h16v16H4z",
            "M9 9h6v6H9z",
            "M9 1v3",
            "M15 1v3",
            "M9 20v3",
            "M15 20v3",
        ],
    ),
    (
        "framework-windows-and-pages",
        &["M2 4h20v16H2z", "M2 9h20", "M6 6.5h.01", "M10 6.5h.01"],
    ),
    (
        "framework-testing-and-plugins",
        &[
            "M10 2v7.527a2 2 0 0 1-.211.896L4.72 20.55a1 1 0 0 0 .9 1.45h12.76a1 1 0 0 0 .9-1.45l-5.069-10.127A2 2 0 0 1 14 9.527V2",
            "M8.5 2h7",
        ],
    ),
];

#[component]
pub fn DocIcon(slug: String) -> Element {
    let paths = icon_paths(&slug);
    rsx! {
        svg {
            class: "h-3.5 w-3.5 shrink-0 opacity-75 transition-opacity duration-150 group-hover:opacity-100",
            view_box: "0 0 24 24",
            fill: "none",
            stroke: "currentColor",
            stroke_width: "1.8",
            stroke_linecap: "round",
            stroke_linejoin: "round",
            "aria-hidden": "true",
            for d in paths {
                path { d: "{d}" }
            }
        }
    }
}

fn icon_paths(slug: &str) -> &'static [&'static str] {
    for (key, paths) in ICONS {
        if *key == slug {
            return paths;
        }
    }
    DEFAULT_ICON
}
