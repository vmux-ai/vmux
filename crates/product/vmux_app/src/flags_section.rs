use dioxus::prelude::*;
use vmux_ui::components::button::{Button, ButtonSize, ButtonVariant};
use vmux_ui::components::collection_toolbar::CollectionToolbar;
use vmux_ui::components::input::{Input, InputSize};
use vmux_ui::components::switch::{Switch, SwitchSize};
use vmux_ui::components::tag::{Tag, TagTone};
use vmux_ui::hooks::send;
use vmux_ui::i18n::{TranslationValue, translate, translate_with};

use vmux_account::settings_flags::{
    ClearFlagOverrideUiEvent, FlagRowSnapshot, FlagRowSource, FlagRowValue, SetFlagOverrideUiEvent,
    SettingsFlagsFilterUiEvent, SettingsFlagsUiState,
};

#[component]
pub fn FlagsSection(index: usize, state: SettingsFlagsUiState) -> Element {
    rsx! {
        section {
            id: "labs",
            class: "scroll-mt-3 py-5 first:pt-3",
            "data-vmux-scroll-section": "{index}",
            header { class: "mb-2.5 px-1",
                h2 { class: "text-[13px] font-semibold text-foreground",
                    {translate("settings-flags-title")}
                }
                p { class: "mt-0.5 text-xs leading-4 text-muted-foreground",
                    {translate("settings-flags-description")}
                }
            }
            div { class: "overflow-hidden rounded-xl border border-border/70 bg-card/65",
                CollectionToolbar {
                    search_query: state.query,
                    search_placeholder: translate("settings-flags-search-placeholder"),
                    on_search_change: EventHandler::new(move |query| {
                        let _ = send(&SettingsFlagsFilterUiEvent { query });
                    }),
                    visible_count: Some(state.rows.len()),
                    total_count: Some(state.total_count as usize),
                    toolbar_label: translate("settings-flags-title"),
                    class: "border-border/60 bg-transparent px-4 py-2.5".to_string(),
                }
                div { class: "px-4 py-2",
                    if state.rows.is_empty() {
                        p { class: "py-4 text-center text-xs text-muted-foreground",
                            {translate("settings-flags-empty")}
                        }
                    } else {
                        div { class: "flex flex-col divide-y divide-border",
                            for row in state.rows {
                                FlagRow { key: "{row.key}", row }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn FlagRow(row: FlagRowSnapshot) -> Element {
    let key = row.key.clone();
    let reset_key = row.key.clone();
    let can_reset = row.source == FlagRowSource::Local && !row.locked_by_env;
    let owner_label = (!row.owner.is_empty()).then(|| {
        translate_with(
            "settings-flags-owner",
            &[("owner", TranslationValue::String(&row.owner))],
        )
    });
    let requires_text = row.requires.join(", ");
    let requires_label = (!row.requires.is_empty()).then(|| {
        translate_with(
            "settings-flags-requires",
            &[("requires", TranslationValue::String(&requires_text))],
        )
    });
    rsx! {
        div {
            "data-flag-key": "{row.key}",
            "data-flag-locked": row.locked_by_env.then_some("true"),
            class: "flex flex-wrap items-center justify-between gap-x-4 gap-y-2 py-3 first:pt-1 last:pb-1 sm:flex-nowrap",
            div { class: "min-w-0 flex-1",
                div { class: "flex flex-wrap items-center gap-2",
                    span { class: "font-mono text-xs font-medium text-foreground",
                        "{row.key}"
                    }
                    FlagSourceBadge { source: row.source }
                    if let Some(owner) = owner_label {
                        span { class: "text-[11px] text-muted-foreground", "{owner}" }
                    }
                }
                if !row.description.is_empty() {
                    p { class: "mt-1 text-xs leading-relaxed text-muted-foreground",
                        "{row.description}"
                    }
                }
                if let Some(requires) = requires_label {
                    p { class: "mt-0.5 font-mono text-[11px] text-muted-foreground",
                        "{requires}"
                    }
                }
                if row.locked_by_env {
                    p { class: "mt-0.5 text-[11px] text-warning",
                        {translate("settings-flags-env-locked")}
                    }
                }
            }
            div { class: "flex shrink-0 items-center gap-2",
                if can_reset {
                    Button {
                        variant: ButtonVariant::Ghost,
                        size: ButtonSize::Xs,
                        onclick: move |_| {
                            let _ = send(&ClearFlagOverrideUiEvent {
                                key: reset_key.clone(),
                            });
                        },
                        {translate("settings-flags-reset")}
                    }
                }
                FlagControl {
                    key_name: key,
                    value: row.value,
                    disabled: row.locked_by_env,
                }
            }
        }
    }
}

#[component]
fn FlagSourceBadge(source: FlagRowSource) -> Element {
    let (tone, label) = match source {
        FlagRowSource::Env => (TagTone::Warning, translate("settings-flags-source-env")),
        FlagRowSource::Local => (TagTone::Primary, translate("settings-flags-source-local")),
        FlagRowSource::Cloud => (TagTone::Info, translate("settings-flags-source-cloud")),
        FlagRowSource::Default => (TagTone::Neutral, translate("settings-flags-source-default")),
    };
    rsx! {
        Tag {
            label,
            tone,
            class: "h-5 px-1.5 text-[10px]".to_string(),
        }
    }
}

#[component]
fn FlagControl(key_name: String, value: FlagRowValue, disabled: bool) -> Element {
    let sanitized = key_name
        .chars()
        .map(|ch| if ch.is_ascii_alphanumeric() { ch } else { '-' })
        .collect::<String>();
    let control_id = format!("vmux-flag-{sanitized}");
    match value {
        FlagRowValue::Bool(checked) => rsx! {
            Switch {
                id: control_id,
                size: SwitchSize::Sm,
                checked: Some(checked),
                disabled,
                on_checked_change: move |next| {
                    let _ = send(&SetFlagOverrideUiEvent {
                        key: key_name.clone(),
                        value: FlagRowValue::Bool(next),
                    });
                },
            }
        },
        FlagRowValue::Int(number) => rsx! {
            Input {
                id: control_id,
                size: InputSize::Sm,
                r#type: "number",
                step: "1",
                disabled,
                value: number.to_string(),
                class: "w-28 min-w-28 text-right tabular-nums",
                onchange: move |event: FormEvent| {
                    if let Ok(parsed) = event.value().trim().parse::<i64>() {
                        let _ = send(&SetFlagOverrideUiEvent {
                            key: key_name.clone(),
                            value: FlagRowValue::Int(parsed),
                        });
                    }
                },
            }
        },
        FlagRowValue::String(text) => rsx! {
            Input {
                id: control_id,
                size: InputSize::Sm,
                r#type: "text",
                disabled,
                value: text,
                class: "w-44 min-w-36",
                onchange: move |event: FormEvent| {
                    let _ = send(&SetFlagOverrideUiEvent {
                        key: key_name.clone(),
                        value: FlagRowValue::String(event.value()),
                    });
                },
            }
        },
    }
}

#[cfg(test)]
mod tests {
    use std::future::Future;
    use std::pin::pin;
    use std::task::{Context, Waker};

    use dioxus::core::VirtualDom;
    use vmux_ui::transport::HostBinding;

    use super::*;

    #[component]
    fn FlagsHarness(state: SettingsFlagsUiState) -> Element {
        rsx! { FlagsSection { index: 0, state } }
    }

    fn render_html(state: SettingsFlagsUiState) -> String {
        let mut dom = VirtualDom::new_with_props(FlagsHarness, FlagsHarnessProps { state });
        dom.provide_root_context(HostBinding::default());
        dom.rebuild_to_vec();
        for _ in 0..8 {
            let mut context = Context::from_waker(Waker::noop());
            let _ = pin!(dom.wait_for_work()).poll(&mut context);
            dom.render_immediate_to_vec();
        }
        dioxus_ssr::render(&dom)
    }

    #[test]
    fn flags_section_renders_default_local_and_env_locked_rows() {
        let default_html = render_html(SettingsFlagsUiState {
            query: String::new(),
            total_count: 1,
            rows: vec![FlagRowSnapshot {
                key: "labs.alpha".into(),
                value: FlagRowValue::Bool(false),
                default: FlagRowValue::Bool(false),
                source: FlagRowSource::Default,
                owner: "runtime".into(),
                description: "Enable experimental alpha pipeline".into(),
                locked_by_env: false,
                requires: Vec::new(),
            }],
        });
        assert!(default_html.contains("labs.alpha"));
        assert!(default_html.contains("Enable experimental alpha pipeline"));
        assert!(default_html.contains("runtime"));
        assert!(default_html.contains("Default"));
        assert!(!default_html.contains(">Reset<"));

        let overridden_html = render_html(SettingsFlagsUiState {
            query: String::new(),
            total_count: 2,
            rows: vec![
                FlagRowSnapshot {
                    key: "labs.batch_size".into(),
                    value: FlagRowValue::Int(64),
                    default: FlagRowValue::Int(16),
                    source: FlagRowSource::Local,
                    owner: "runtime".into(),
                    description: "Batch size".into(),
                    locked_by_env: false,
                    requires: Vec::new(),
                },
                FlagRowSnapshot {
                    key: "labs.channel".into(),
                    value: FlagRowValue::String("canary".into()),
                    default: FlagRowValue::String("stable".into()),
                    source: FlagRowSource::Local,
                    owner: "release".into(),
                    description: "Channel".into(),
                    locked_by_env: false,
                    requires: Vec::new(),
                },
            ],
        });
        assert!(overridden_html.contains("Local"));
        assert!(overridden_html.contains("Reset"));
        assert!(overridden_html.contains("value=\"64\""));
        assert!(overridden_html.contains("value=\"canary\""));

        let locked_html = render_html(SettingsFlagsUiState {
            query: String::new(),
            total_count: 1,
            rows: vec![FlagRowSnapshot {
                key: "labs.env_locked".into(),
                value: FlagRowValue::Bool(true),
                default: FlagRowValue::Bool(false),
                source: FlagRowSource::Env,
                owner: "security".into(),
                description: "Controlled by VMUX_FLAG".into(),
                locked_by_env: true,
                requires: Vec::new(),
            }],
        });
        assert!(
            locked_html.contains("data-flag-locked=\"true\""),
            "{locked_html}"
        );
        assert!(locked_html.contains("data-disabled=true"), "{locked_html}");
        assert!(locked_html.contains("disabled=true"), "{locked_html}");
        assert!(
            locked_html.contains("Locked by VMUX_FLAG environment variable"),
            "{locked_html}"
        );
        assert!(!locked_html.contains(">Reset<"), "{locked_html}");
    }
}
