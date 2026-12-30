use dioxus::prelude::*;
use vmux_api::icon::{BuiltinIcon, PageIcon};

use super::brands::{BrandGlyph, HomebrewIcon, McpIcon, NpmIcon, ProtocolIcon};
use super::{GitSymbol, LineIcon};
use crate::components::avatar::ProviderThumbnail;
use crate::components::icon::Icon;
use crate::favicon::Favicon;
use crate::file_icon::TypeIcon;

#[component]
pub fn LineIconView(icon: LineIcon, class: String) -> Element {
    if let Ok(symbol) = GitSymbol::try_from(icon) {
        return rsx! { GitSymbolView { symbol, class } };
    }
    let mut d = String::new();
    for path in icon.as_ref() {
        d.push_str("M0 0 ");
        d.push_str(path);
        d.push(' ');
    }
    rsx! {
        Icon { class: "{class}", stroke_width: 1.8,
            path { d, fill: if icon == LineIcon::Pause { "currentColor" } else { "none" } }
        }
    }
}

#[component]
pub fn GitSymbolView(symbol: GitSymbol, class: String) -> Element {
    rsx! {
        svg {
            class: "{class}",
            view_box: "0 0 16 16",
            fill: "currentColor",
            "aria-hidden": "true",
            for d in symbol.as_ref() {
                path { d: "{d}" }
            }
        }
    }
}

#[component]
pub fn GitIconView(class: String) -> Element {
    rsx! {
        svg {
            class: "{class}",
            view_box: "0 0 24 24",
            "aria-hidden": "true",
            xmlns: "http://www.w3.org/2000/svg",
            path {
                fill: "#a1a1aa",
                d: "M23.546 10.93 13.067.452a1.548 1.548 0 0 0-2.188 0L8.708 2.627l2.76 2.76a1.84 1.84 0 0 1 2.327 2.341l2.658 2.66a1.84 1.84 0 1 1-1.107 1.04L12.87 8.952v6.517a1.84 1.84 0 1 1-1.513-.052V8.835a1.84 1.84 0 0 1-1.004-2.41L7.633 3.703.452 10.881a1.548 1.548 0 0 0 0 2.188l10.48 10.477a1.548 1.548 0 0 0 2.186 0l10.428-10.43a1.548 1.548 0 0 0 0-2.186Z",
            }
        }
    }
}

#[component]
pub fn BuiltinIconView(icon: BuiltinIcon, class: String) -> Element {
    match icon {
        BuiltinIcon::Info => rsx! { Icon { class,
            circle { cx: "12", cy: "12", r: "10" }
            path { d: "M12 16v-4M12 8h.01" }
        } },
        BuiltinIcon::Containers => rsx! { Icon { class,
            path { d: "M12 1 17 4v6l-5 3-5-3V4l5-3Z" }
            path { d: "m7 4 5 3 5-3M12 7v6" }
            path { d: "M6 11 11 14v6l-5 3-5-3v-6l5-3Z" }
            path { d: "m1 14 5 3 5-3M6 17v6" }
            path { d: "M18 11 23 14v6l-5 3-5-3v-6l5-3Z" }
            path { d: "m13 14 5 3 5-3M18 17v6" }
        } },
        BuiltinIcon::Computer => rsx! { Icon { class,
            rect { x: "2", y: "3", width: "20", height: "14", rx: "2" }
            path { d: "M8 21h8m-7-4v4m6-4v4" }
            path { d: "M12 6 16 8.3v4.4L12 15l-4-2.3V8.3L12 6Zm-4 2.3 4 2.2 4-2.2M12 15v-4.5" }
        } },
        BuiltinIcon::Docker => rsx! { Icon { class,
            path { fill: "currentColor", stroke: "none", d: "M13.983 11.078h2.119a.186.186 0 0 0 .186-.185V9.006a.186.186 0 0 0-.186-.186h-2.119a.185.185 0 0 0-.185.185v1.888c0 .102.083.185.185.185m-2.954-5.43h2.118a.186.186 0 0 0 .186-.186V3.574a.186.186 0 0 0-.186-.185h-2.118a.185.185 0 0 0-.186.185v1.888c0 .102.083.185.186.185m0 2.716h2.118a.186.186 0 0 0 .186-.186V6.29a.186.186 0 0 0-.186-.185h-2.118a.185.185 0 0 0-.186.185v1.887c0 .103.083.187.186.187m-2.93 0h2.119a.186.186 0 0 0 .185-.186V6.29a.186.186 0 0 0-.185-.185H8.099a.185.185 0 0 0-.185.185v1.887c0 .103.082.187.185.187m-2.964 0h2.118a.186.186 0 0 0 .186-.186V6.29a.186.186 0 0 0-.186-.185H5.135a.185.185 0 0 0-.185.185v1.887c0 .103.083.187.185.187m5.894 2.714h2.118a.185.185 0 0 0 .186-.185V9.006a.186.186 0 0 0-.186-.186h-2.118a.186.186 0 0 0-.186.186v1.887c0 .102.083.185.186.185m-2.93 0h2.119a.185.185 0 0 0 .185-.185V9.006a.186.186 0 0 0-.185-.186H8.099a.185.185 0 0 0-.185.186v1.887c0 .102.082.185.185.185m-2.964 0h2.118a.185.185 0 0 0 .186-.185V9.006a.186.186 0 0 0-.186-.186H5.135a.185.185 0 0 0-.185.186v1.887c0 .102.083.185.185.185m-2.919 0h2.118a.185.185 0 0 0 .186-.185V9.006a.186.186 0 0 0-.186-.186H2.216a.186.186 0 0 0-.185.186v1.887c0 .102.083.185.185.185M23.763 9.89c-.065-.051-.672-.51-1.954-.51-.338.001-.675.029-1.008.086-.248-1.7-1.653-2.529-1.716-2.566l-.344-.199-.226.327c-.283.438-.49.922-.612 1.43-.23.971-.09 1.883.403 2.663-.595.332-1.55.413-1.744.42H.751a.751.751 0 0 0-.75.748 11.376 11.376 0 0 0 .692 4.062c.545 1.428 1.355 2.48 2.407 3.124 1.178.722 3.092 1.135 5.256 1.135.978.003 1.955-.086 2.916-.264a12.17 12.17 0 0 0 3.805-1.382c.98-.568 1.86-1.288 2.61-2.133 1.252-1.418 1.998-2.997 2.553-4.4h.221c1.372 0 2.215-.549 2.68-1.009.309-.293.55-.65.707-1.046l.098-.288Z" }
        } },
        BuiltinIcon::Archive => rsx! { LineIconView { icon: LineIcon::Archive, class } },
        BuiltinIcon::Terminal => rsx! { Icon { class: "{class}",
            path { d: "m4 17 6-6-6-6" }
            path { d: "M12 19h8" }
        } },
        BuiltinIcon::Files => rsx! { Icon { class: "{class}",
            path { d: "M15 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V7Z" }
            path { d: "M14 2v4a2 2 0 0 0 2 2h4" }
        } },
        BuiltinIcon::Code => rsx! { Icon { class: "{class}",
            path { d: "m5 8-3 4 3 4" }
            path { d: "m19 8 3 4-3 4" }
            path { d: "m14 4-4 16" }
        } },
        BuiltinIcon::Project => rsx! { Icon { class: "{class}",
            path { d: "M4.5 16.5c-1.5 1.26-2 5-2 5s3.74-.5 5-2c.71-.84.7-2.13-.09-2.91a2.18 2.18 0 0 0-2.91-.09Z" }
            path { d: "m12 15-3-3a22 22 0 0 1 2-3.95A12.58 12.58 0 0 1 22 2c0 2.72-.78 7.5-6.05 11a22.35 22.35 0 0 1-3.95 2Z" }
            path { d: "M9 12H4s.55-3.03 2-4c1.62-1.08 5 0 5 0" }
            path { d: "M12 15v5s3.03-.55 4-2c1.08-1.62 0-5 0-5" }
            circle { cx: "17", cy: "7", r: "1" }
        } },
        BuiltinIcon::Brain => rsx! { LineIconView {
            icon: LineIcon::Brain,
            class: class.clone(),
        } },
        BuiltinIcon::Server => rsx! { Icon { class: "{class}",
            path { d: "M4 4h16a2 2 0 0 1 2 2v2a2 2 0 0 1-2 2H4a2 2 0 0 1-2-2V6a2 2 0 0 1 2-2Z" }
            path { d: "M4 14h16a2 2 0 0 1 2 2v2a2 2 0 0 1-2 2H4a2 2 0 0 1-2-2v-2a2 2 0 0 1 2-2Z" }
            path { d: "M6 7h.01" }
            path { d: "M6 17h.01" }
        } },
        BuiltinIcon::Container => rsx! { LineIconView {
            icon: LineIcon::Package,
            class: class.clone(),
        } },
        BuiltinIcon::Settings => rsx! { Icon { class: "{class}",
            circle { cx: "12", cy: "12", r: "3" }
            path { d: "M19.4 15a1.65 1.65 0 0 0 .33 1.82l.06.06a2 2 0 1 1-2.83 2.83l-.06-.06a1.65 1.65 0 0 0-1.82-.33 1.65 1.65 0 0 0-1 1.51V21a2 2 0 0 1-4 0v-.09A1.65 1.65 0 0 0 9 19.4a1.65 1.65 0 0 0-1.82.33l-.06.06a2 2 0 1 1-2.83-2.83l.06-.06a1.65 1.65 0 0 0 .33-1.82 1.65 1.65 0 0 0-1.51-1H3a2 2 0 0 1 0-4h.09A1.65 1.65 0 0 0 4.6 9a1.65 1.65 0 0 0-.33-1.82l-.06-.06a2 2 0 1 1 2.83-2.83l.06.06a1.65 1.65 0 0 0 1.82.33H9a1.65 1.65 0 0 0 1-1.51V3a2 2 0 0 1 4 0v.09a1.65 1.65 0 0 0 1 1.51 1.65 1.65 0 0 0 1.82-.33l.06-.06a2 2 0 1 1 2.83 2.83l-.06.06a1.65 1.65 0 0 0-.33 1.82V9a1.65 1.65 0 0 0 1.51 1H21a2 2 0 0 1 0 4h-.09a1.65 1.65 0 0 0-1.51 1z" }
        } },
        BuiltinIcon::Keyboard => rsx! { Icon { class: "{class}",
            rect { x: "2.5", y: "5", width: "19", height: "14", rx: "2.5" }
            path { d: "M6 9h2M11 9h2M16 9h2M6 13h2M11 13h2M16 13h2M8 16h8" }
        } },
        BuiltinIcon::Clock => rsx! { Icon { class: "{class}",
            circle { cx: "12", cy: "12", r: "10" }
            path { d: "M12 6v6l4 2" }
        } },
        BuiltinIcon::Layers => rsx! { Icon { class: "{class}",
            path { d: "M12.83 2.18a2 2 0 0 0-1.66 0L2.6 6.08a1 1 0 0 0 0 1.83l8.58 3.91a2 2 0 0 0 1.66 0l8.58-3.9a1 1 0 0 0 0-1.83Z" }
            path { d: "m22 17.65-9.17 4.16a2 2 0 0 1-1.66 0L2 17.65" }
            path { d: "m22 12.65-9.17 4.16a2 2 0 0 1-1.66 0L2 12.65" }
        } },
        BuiltinIcon::Planet => rsx! { LineIconView {
            icon: LineIcon::Planet,
            class: class.clone(),
        } },
        BuiltinIcon::Users => rsx! { Icon { class: "{class}",
            path { d: "M16 21v-2a4 4 0 0 0-4-4H6a4 4 0 0 0-4 4v2" }
            circle { cx: "9", cy: "7", r: "4" }
            path { d: "M22 21v-2a4 4 0 0 0-3-3.87" }
            path { d: "M16 3.13a4 4 0 0 1 0 7.75" }
        } },
        BuiltinIcon::Sparkles => rsx! { Icon { class: "{class}",
            path { fill: "currentColor", stroke: "none", d: "M11.95 2.5c.7 4.42 3.13 6.85 7.55 7.55-4.42.7-6.85 3.13-7.55 7.55-.7-4.42-3.13-6.85-7.55-7.55 4.42-.7 6.85-3.13 7.55-7.55Z" }
            path { fill: "currentColor", stroke: "none", d: "M18.7 2.9c.18 1.15.81 1.78 1.96 1.96-1.15.18-1.78.81-1.96 1.96-.18-1.15-.81-1.78-1.96-1.96 1.15-.18 1.78-.81 1.96-1.96Z" }
        } },
        BuiltinIcon::Activity => rsx! { Icon { class: "{class}",
            path { d: "M22 12h-4l-3 9L9 3l-3 9H2" }
        } },
        BuiltinIcon::Puzzle => rsx! { Icon { class: "{class}",
            path { d: "M20.5 11H19V7c0-1.1-.9-2-2-2h-4V3.5C13 2.12 11.88 1 10.5 1S8 2.12 8 3.5V5H4c-1.1 0-1.99.9-1.99 2v3.8H3.5c1.49 0 2.7 1.21 2.7 2.7s-1.21 2.7-2.7 2.7H2V20c0 1.1.9 2 2 2h3.8v-1.5c0-1.49 1.21-2.7 2.7-2.7 1.49 0 2.7 1.21 2.7 2.7V22H17c1.1 0 2-.9 2-2v-4h1.5c1.38 0 2.5-1.12 2.5-2.5S21.88 11 20.5 11z" }
        } },
        BuiltinIcon::Hammer => rsx! { Icon { class: "{class}",
            path { d: "M14.7 6.3a1 1 0 0 0 0 1.4l1.6 1.6a1 1 0 0 0 1.4 0l3.77-3.77a6 6 0 0 1-7.94 7.94l-6.91 6.91a2.12 2.12 0 0 1-3-3l6.91-6.91a6 6 0 0 1 7.94-7.94Z" }
        } },
        BuiltinIcon::Toolbox => rsx! { Icon { class: "{class}",
            path { d: "M8 8V6a2 2 0 0 1 2-2h4a2 2 0 0 1 2 2v2" }
            path { d: "M4 8h16a2 2 0 0 1 2 2v9a2 2 0 0 1-2 2H4a2 2 0 0 1-2-2v-9a2 2 0 0 1 2-2Z" }
            path { d: "M2 13h20" }
            path { d: "M9 13v3h6v-3" }
        } },
        BuiltinIcon::Vault => rsx! { LineIconView {
            icon: LineIcon::RefreshCw,
            class: class.clone(),
        } },
        BuiltinIcon::Smartphone => rsx! { Icon { class: "{class}",
            rect { x: "6", y: "2", width: "12", height: "20", rx: "3" }
            path { d: "M10 5h4" }
            path { d: "M10 18h4" }
        } },
        BuiltinIcon::GitBranch => {
            rsx! { GitIconView { class } }
        }
        BuiltinIcon::GitCommit => rsx! { LineIconView { icon: LineIcon::GitCommit, class } },
        BuiltinIcon::Branch => rsx! { LineIconView { icon: LineIcon::GitBranch, class } },
        BuiltinIcon::Bookmark => rsx! { Icon { class: "{class}",
            path { d: "M19 21l-7-5-7 5V5a2 2 0 0 1 2-2h10a2 2 0 0 1 2 2z" }
        } },
        BuiltinIcon::CheckCircle => rsx! { Icon { class: "{class}",
            circle { cx: "12", cy: "12", r: "9" }
            path { d: "m8 12 2.5 2.5L16 9" }
        } },
        BuiltinIcon::MessagesRound => rsx! { LineIconView {
            icon: LineIcon::MessagesRound,
            class: class.clone(),
        } },
        BuiltinIcon::ListTodo => rsx! { Icon { class: "{class}",
            path { d: "M13 5h8" }
            path { d: "M13 12h8" }
            path { d: "M13 19h8" }
            path { d: "m3 7 2 2 4-4" }
            rect { x: "3", y: "15", width: "6", height: "6", rx: "1" }
        } },
        BuiltinIcon::Search => rsx! { LineIconView {
            icon: LineIcon::Search,
            class: class.clone(),
        } },
        BuiltinIcon::Globe => rsx! { LineIconView {
            icon: LineIcon::Globe,
            class: class.clone(),
        } },
        BuiltinIcon::Nushell => {
            rsx! { BrandGlyph { class: class.clone(), d: "M0 16.338h1.25v-5.7c.417-.624 1.205-1.309 2.127-1.309 1.176 0 1.34.64 1.34 2.247v4.762h1.25v-5.685c0-1.458-.67-2.32-2.202-2.32-.923 0-1.964.46-2.59 1.264l-.103-1.1H0Zm10.177-7.842h-1.25v5.698c0 1.46.745 2.307 2.263 2.307.921 0 1.889-.431 2.514-1.22l.104 1.057h1.072V8.496h-1.25v5.773c-.432.67-1.265 1.25-2.129 1.25-.907 0-1.324-.446-1.324-1.458zm8.11-.997-.61.952 5.251 3.229-5.251 3.244.669.922L24 12.32v-1.28z" } }
        }
        BuiltinIcon::Bash => {
            rsx! { BrandGlyph { class: class.clone(), d: "M21.038 4.9l-7.577-4.498C13.009.134 12.505 0 12 0c-.505 0-1.009.134-1.462.403L2.961 4.9C2.057 5.437 1.5 6.429 1.5 7.503v8.995c0 1.073.557 2.066 1.462 2.603l7.577 4.497C10.991 23.866 11.495 24 12 24c.505 0 1.009-.134 1.461-.402l7.577-4.497c.904-.537 1.462-1.529 1.462-2.603V7.503c0-1.074-.557-2.066-1.462-2.603zM9.485 19.184c-.193.114-.355.021-.355-.207v-.495c0-.114.075-.246.168-.3l1.887-1.13c.05-.029.09-.004.09.056v.494c0 .06-.037.094-.087.123zm5.685-.238l.013.646c.001.078-.05.167-.111.198l-.383.22c-.061.031-.111-.007-.112-.085l-.013-.65c-.328.136-.66.169-.872.084-.04-.016-.057-.075-.041-.142l.139-.584c.011-.046.036-.092.069-.121.012-.011.024-.02.036-.026.022-.011.043-.014.062-.006.229.077.521.041.802-.101.357-.181.596-.545.592-.907-.003-.328-.181-.465-.613-.468-.55.001-1.064-.107-1.072-.917-.007-.667.34-1.361.889-1.8l-.007-.652c-.001-.08.048-.168.111-.2l.37-.236c.061-.031.111.007.112.087l.006.653c.273-.109.511-.138.726-.088.047.012.067.076.048.151l-.144.578c-.011.044-.036.088-.065.116-.012.012-.025.021-.038.028-.019.01-.038.013-.057.009-.098-.022-.332-.073-.699.113-.385.195-.52.53-.517.778.003.297.155.387.681.396.7.012 1.003.318 1.01 1.023.008.738-.361 1.482-.927 1.937z" } }
        }
        BuiltinIcon::Zsh => {
            rsx! { BrandGlyph { class: class.clone(), d: "M11.415 5.038a.58.58 0 0 0-.543.197L.135 18.021a.58.58 0 0 0 .071.814.58.58 0 0 0 .815-.07L11.757 5.979a.58.58 0 0 0-.07-.815.6.6 0 0 0-.272-.126m-8.113.317a3.133 3.133 0 0 0-3.12 3.12 3.13 3.13 0 0 0 3.12 3.119A3.133 3.133 0 0 0 6.42 8.475a3.13 3.13 0 0 0-3.119-3.119m0 1.806a1.3 1.3 0 0 1 1.314 1.313 1.3 1.3 0 0 1-1.314 1.312A1.3 1.3 0 0 1 1.99 8.475a1.3 1.3 0 0 1 1.312-1.314m5.253 5.253a3.13 3.13 0 0 0-3.119 3.119 3.13 3.13 0 0 0 3.12 3.118 3.133 3.133 0 0 0 3.118-3.12 3.133 3.133 0 0 0-3.119-3.118m0 1.805a1.3 1.3 0 0 1 1.313 1.314c0 .735-.577 1.312-1.312 1.312a1.3 1.3 0 0 1-1.314-1.312 1.3 1.3 0 0 1 1.313-1.314m7.201 3.276a.58.58 0 0 0-.578.578.58.58 0 0 0 .578.578h7.666a.58.58 0 0 0 .579-.578.58.58 0 0 0-.579-.578Z" } }
        }
        BuiltinIcon::Acp => rsx! { ProtocolIcon { class } },
        BuiltinIcon::Homebrew => rsx! { HomebrewIcon { class } },
        BuiltinIcon::Mcp => rsx! { McpIcon { class } },
        BuiltinIcon::Npm => rsx! { NpmIcon { class } },
    }
}

#[component]
pub fn PageIconView(
    icon: PageIcon,
    url: String,
    img_class: String,
    icon_class: String,
    #[props(default)] app_scheme: Option<String>,
) -> Element {
    let file_entry = url.split(['?', '#']).next() == Some("file://");
    if file_entry && let PageIcon::Builtin(builtin) = &icon {
        return rsx! { BuiltinIconView { icon: *builtin, class: icon_class } };
    }
    if url.starts_with("file:") && icon.as_ref().is_empty() {
        let is_dir = url.ends_with('/');
        return rsx! { TypeIcon { path: url, is_dir, class: icon_class } };
    }
    if let PageIcon::Builtin(builtin) = &icon {
        return rsx! { BuiltinIconView { icon: *builtin, class: icon_class } };
    }
    let favicon_url = icon.as_ref().to_string();
    let session_detail = url
        .split_once("://")
        .filter(|(scheme, _)| {
            !scheme.is_empty()
                && !matches!(
                    scheme.to_ascii_lowercase().as_str(),
                    "http" | "https" | "ftp" | "file" | "ws" | "wss"
                )
        })
        .and_then(|(_, rest)| rest.strip_prefix("sessions/"))
        .and_then(|path| path.split(['?', '#']).next())
        .is_some_and(|path| !path.trim_matches('/').is_empty());
    if session_detail && !favicon_url.is_empty() {
        return rsx! {
            span { class: "inline-flex {img_class}",
                ProviderThumbnail {
                    src: Some(favicon_url.clone()),
                    seed: favicon_url,
                    background: String::new(),
                    alt: String::new(),
                    class: "size-full text-[6px]".to_string(),
                }
            }
        };
    }
    rsx! {
        Favicon {
            favicon_url,
            url,
            class: img_class,
            globe_class: icon_class,
            app_scheme,
        }
    }
}
