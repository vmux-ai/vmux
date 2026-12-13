pub mod accordion;
pub mod address;
#[cfg(feature = "product")]
pub mod agent_menu;
pub mod alert_dialog;
#[cfg(feature = "product")]
pub mod api_key;
pub mod avatar;
pub mod badge;
pub mod breadcrumb;
#[cfg(feature = "product")]
pub mod browser;
pub mod button;
pub mod card;
pub mod checkbox;
#[cfg(feature = "product")]
pub mod choice;
pub mod code;
pub mod combobox;
pub mod command_palette;
#[cfg(feature = "product")]
pub mod composer;
#[cfg(feature = "product")]
pub mod composer_bar;
#[cfg(feature = "product")]
pub mod connector_authorization;
pub mod connector_icon;
#[cfg(feature = "product")]
pub mod connector_link;
pub mod context_menu;
pub mod conversation;
pub mod copy;
pub mod data_table;
pub mod date_picker;
pub mod dialog;
pub mod diff_viewer;
pub mod drawer;
pub mod dropdown;
pub mod effort_menu;
pub mod error_state;
pub mod field;
pub mod filter;
pub mod floating;
pub mod hover_card;
pub mod icon;
pub mod inline_edit;
pub mod input;
pub mod kanban;
pub mod kbd;
pub mod live_view_menu;
pub mod log_viewer;
pub mod manager;
pub mod markdown_view;
#[cfg(feature = "product")]
pub mod mcp_menu;
pub mod menu_items;
#[cfg(feature = "product")]
pub mod message;
pub mod meter;
#[cfg(feature = "product")]
pub mod model_menu;
pub mod motion;
pub mod notice;
pub mod number_field;
pub mod otp_input;
pub mod page;
pub mod page_address;
pub mod pagination;
#[cfg(feature = "product")]
pub mod permission_menu;
pub mod popover;
pub mod popup;
pub mod progress;
#[cfg(feature = "product")]
pub mod project_picker;
#[cfg(feature = "product")]
pub mod prompt;
pub mod prompt_box;
#[cfg(feature = "product")]
pub mod prompt_media_options;
pub mod property_form;
pub mod property_grid;
pub mod radio;
pub mod resize;
pub mod scroll_area;
pub mod segmented_control;
pub mod select;
pub mod separator;
#[cfg(feature = "product")]
pub mod setup;
pub mod sheet;
pub mod skeleton;
pub mod slider;
pub mod sortable;
pub mod split_pane;
pub mod start_hero;
#[cfg(feature = "product")]
pub mod starter_prompts;
pub mod switch;
pub mod tabs;
pub mod tag;
pub mod textarea;
pub mod theme_picker;
pub mod timeline;
pub mod toast;
pub mod toggle_group;
pub mod tooltip;
pub mod tree_row;
pub mod tree_view;
pub mod video_preview;
pub mod virtual_list;

#[cfg(test)]
mod naming_policy {
    use std::path::Path;

    #[test]
    fn every_component_is_named_like_an_element() {
        let crates_dir = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .and_then(Path::parent)
            .expect("crates dir");
        let mut offenders = Vec::new();
        walk_rs_files(crates_dir, &mut |path, source| {
            for (index, name) in component_names(source) {
                if !name.starts_with(char::is_uppercase) {
                    offenders.push(format!("{}:{}: {name}", path.display(), index + 1));
                }
            }
        });
        assert!(
            offenders.is_empty(),
            "components must be PascalCase so they read as elements in rsx:\n{}",
            offenders.join("\n")
        );
    }

    #[test]
    fn nothing_returns_an_element_without_being_a_component() {
        let crates_dir = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .and_then(Path::parent)
            .expect("crates dir");
        let mut offenders = Vec::new();
        walk_rs_files(crates_dir, &mut |path, source| {
            if path.ends_with("components.rs") {
                return;
            }
            for (index, name) in element_fns_without_component(source) {
                offenders.push(format!("{}:{}: {name}", path.display(), index + 1));
            }
        });
        assert!(
            offenders.is_empty(),
            "these return Element, so they are components — add #[component], name them \
             PascalCase, take owned props, and render them as `Foo {{ .. }}`:\n{}",
            offenders.join("\n")
        );
    }

    #[test]
    fn static_component_styles_use_tailwind() {
        let components_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/components");
        let mut offenders = Vec::new();
        walk_rs_files(&components_dir, &mut |path, source| {
            for (index, line) in source.lines().enumerate() {
                let line = line.trim_start();
                if static_style_literal(line) || static_css_attribute(line) {
                    offenders.push(format!("{}:{}: {}", path.display(), index + 1, line.trim()));
                }
            }
        });
        assert!(
            offenders.is_empty(),
            "static component styles belong in Tailwind classes:\n{}",
            offenders.join("\n")
        );
    }

    fn static_style_literal(line: &str) -> bool {
        let Some(value) = line.strip_prefix("style: \"") else {
            return false;
        };
        !value.contains('{')
    }

    fn static_css_attribute(line: &str) -> bool {
        const PREFIXES: &[&str] = &[
            "background:",
            "background_color:",
            "border:",
            "border_color:",
            "border_radius:",
            "border_style:",
            "border_width:",
            "bottom:",
            "box_shadow:",
            "box_sizing:",
            "color:",
            "cursor:",
            "display:",
            "flex:",
            "flex_basis:",
            "flex_direction:",
            "flex_grow:",
            "flex_shrink:",
            "flex_wrap:",
            "font_family:",
            "font_size:",
            "font_style:",
            "font_weight:",
            "gap:",
            "grid:",
            "inset:",
            "justify_content:",
            "left:",
            "letter_spacing:",
            "line_height:",
            "margin:",
            "margin_bottom:",
            "margin_left:",
            "margin_right:",
            "margin_top:",
            "max_height:",
            "max_width:",
            "min_height:",
            "min_width:",
            "opacity:",
            "overflow:",
            "overflow_x:",
            "overflow_y:",
            "padding:",
            "padding_bottom:",
            "padding_left:",
            "padding_right:",
            "padding_top:",
            "position:",
            "right:",
            "text_align:",
            "text_decoration:",
            "top:",
            "transform:",
            "transition:",
            "visibility:",
            "white_space:",
            "z_index:",
        ];
        PREFIXES.iter().any(|prefix| {
            line.strip_prefix(prefix)
                .is_some_and(|value| value.trim_start().starts_with('"') && !value.contains('{'))
        })
    }

    fn element_fns_without_component(source: &str) -> Vec<(usize, String)> {
        let lines: Vec<&str> = source.lines().collect();
        let mut found = Vec::new();
        for (index, line) in lines.iter().enumerate() {
            let trimmed = line.trim_start();
            if trimmed.starts_with("//") {
                continue;
            }
            let rest = ["fn ", "pub fn ", "pub(crate) fn ", "pub(super) fn "]
                .iter()
                .find_map(|prefix| trimmed.strip_prefix(prefix));
            let Some(rest) = rest else {
                continue;
            };
            let signature: String = lines[index..lines.len().min(index + 14)].join("\n");
            let Some(head) = signature.split_once('{').map(|(head, _)| head) else {
                continue;
            };
            if !head.contains("-> Element") {
                continue;
            }
            let mut attr_depth = 0i32;
            let mut annotated = false;
            for previous in lines[..index].iter().rev() {
                let previous = previous.trim();
                if previous.is_empty() || previous.starts_with("//") {
                    continue;
                }
                if previous == "#[component]"
                    || previous.starts_with("#[page(")
                    || previous.starts_with("#[vmux_page::page(")
                    || previous.starts_with("#[vmux_sdk::page::page(")
                    || previous.starts_with("#[vmux_sdk::prelude::page(")
                {
                    annotated = true;
                    break;
                }
                for ch in previous.chars().rev() {
                    if ch == ']' {
                        attr_depth += 1;
                    } else if ch == '[' {
                        attr_depth -= 1;
                    }
                }
                if attr_depth > 0 || previous.starts_with('#') {
                    continue;
                }
                break;
            }
            if annotated {
                continue;
            }
            let name: String = rest
                .chars()
                .take_while(|c| c.is_alphanumeric() || *c == '_')
                .collect();
            if !name.is_empty() {
                found.push((index, name));
            }
        }
        found
    }

    fn component_names(source: &str) -> Vec<(usize, String)> {
        let lines: Vec<&str> = source.lines().collect();
        let mut found = Vec::new();
        for (index, line) in lines.iter().enumerate() {
            if line.trim() != "#[component]" {
                continue;
            }
            let Some((offset, signature)) =
                lines[index + 1..]
                    .iter()
                    .enumerate()
                    .find(|(_, candidate)| {
                        let candidate = candidate.trim_start();
                        !candidate.starts_with('#') && !candidate.starts_with("//")
                    })
            else {
                continue;
            };
            let Some(rest) = signature.split("fn ").nth(1) else {
                continue;
            };
            let name: String = rest
                .chars()
                .take_while(|c| c.is_alphanumeric() || *c == '_')
                .collect();
            if !name.is_empty() {
                found.push((index + 1 + offset, name));
            }
        }
        found
    }

    fn walk_rs_files(dir: &Path, visit: &mut dyn FnMut(&Path, &str)) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                if path.file_name().and_then(|name| name.to_str()) == Some("target") {
                    continue;
                }
                walk_rs_files(&path, visit);
            } else if path.extension().and_then(|ext| ext.to_str()) == Some("rs")
                && let Ok(source) = std::fs::read_to_string(&path)
            {
                visit(&path, &source);
            }
        }
    }

    #[test]
    fn the_scan_catches_a_lower_case_component() {
        let source = "#[component]\nfn my_widget() -> Element { rsx! {} }\n";
        let found = component_names(source);
        assert_eq!(found.len(), 1, "expected one component, got {found:?}");
        assert_eq!(found[0].1, "my_widget");
        assert!(!found[0].1.starts_with(char::is_uppercase));
    }

    #[test]
    fn the_scan_looks_past_attributes_and_doc_comments() {
        for between in ["#[allow(non_snake_case)]", "/// Doc.", "// Note."] {
            let source =
                format!("#[component]\n{between}\npub fn Widget() -> Element {{ rsx! {{}} }}\n");
            let found = component_names(&source);
            assert_eq!(found.len(), 1, "missed the component after {between:?}");
            assert_eq!(found[0].1, "Widget");
        }
    }
}
