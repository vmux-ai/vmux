#![allow(non_snake_case)]

use dioxus::prelude::*;
use vmux_flex::{FlexDirection, Val};

use crate::tui::components::{Rule, Text, View};
use crate::tui::style::{BorderStyle, Color, EdgeInsets};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TuiTabItem {
    pub id: String,
    pub label: String,
    pub dirty: bool,
}

#[component]
pub fn TuiTabs(tabs: Vec<TuiTabItem>, active_id: String) -> Element {
    rsx! {
        View { direction: FlexDirection::Row, column_gap: 1,
            for tab in tabs {
                {
                    let active = tab.id == active_id;
                    let prefix = if tab.dirty { "* " } else { "" };
                    let label = if active {
                        format!("[ {prefix}{} ]", tab.label)
                    } else {
                        format!("  {prefix}{}  ", tab.label)
                    };
                    rsx! {
                        Text {
                            key: "tui-tab-{tab.id}",
                            text: label,
                            bold: active,
                            reverse: active,
                            dim: !active,
                        }
                    }
                }
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TuiRadioOption {
    pub value: String,
    pub label: String,
    pub disabled: bool,
}

#[component]
pub fn TuiRadioGroup(options: Vec<TuiRadioOption>, value: String) -> Element {
    rsx! {
        View { direction: FlexDirection::Column, row_gap: 0,
            for option in options {
                {
                    let checked = option.value == value;
                    let bullet = if checked { "(*)" } else { "( )" };
                    rsx! {
                        Text {
                            key: "tui-radio-{option.value}",
                            text: format!("{bullet} {}", option.label),
                            bold: checked,
                            dim: option.disabled,
                        }
                    }
                }
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TuiAccordionSection {
    pub id: String,
    pub title: String,
    pub body: String,
}

#[component]
pub fn TuiAccordion(sections: Vec<TuiAccordionSection>, expanded_ids: Vec<String>) -> Element {
    rsx! {
        View { direction: FlexDirection::Column, row_gap: 0,
            for section in sections {
                {
                    let open = expanded_ids.iter().any(|id| id == &section.id);
                    let arrow = if open { "v" } else { ">" };
                    rsx! {
                        View { key: "tui-acc-{section.id}", direction: FlexDirection::Column,
                            Text { text: format!("{arrow} {}", section.title), bold: open }
                            if open {
                                Text { text: format!("  {}", section.body), dim: true }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[component]
pub fn TuiProgress(
    value: f64,
    #[props(default = 100.0)] max: f64,
    #[props(default = 20)] width: usize,
    #[props(default)] label: String,
) -> Element {
    let ratio = if value.is_finite() && max.is_finite() && max > 0.0 {
        (value / max).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let filled = ((ratio * width as f64).round() as usize).min(width);
    let empty = width.saturating_sub(filled);
    let bar = format!(
        "[{}{}] {:3.0}%",
        "=".repeat(filled),
        ".".repeat(empty),
        ratio * 100.0
    );
    let line = if label.is_empty() {
        bar
    } else {
        format!("{label} {bar}")
    };
    rsx! { Text { text: line } }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TuiToastItem {
    pub id: String,
    pub title: String,
    pub detail: Option<String>,
}

#[component]
pub fn TuiToastStack(items: Vec<TuiToastItem>) -> Element {
    rsx! {
        View { direction: FlexDirection::Column, row_gap: 1,
            for item in items {
                View {
                    key: "tui-toast-{item.id}",
                    direction: FlexDirection::Column,
                    border: BorderStyle::Rounded,
                    padding: EdgeInsets::xy(1, 0),
                    width: Val::Px(42.0),
                    Text { text: item.title, bold: true }
                    if let Some(detail) = item.detail {
                        Text { text: detail, dim: true }
                    }
                }
            }
        }
    }
}

#[component]
pub fn TuiSeparator(#[props(default)] vertical: bool, #[props(default)] color: Color) -> Element {
    rsx! { Rule { vertical, fg: color } }
}
