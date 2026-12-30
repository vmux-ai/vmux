#![allow(non_snake_case)]

use crate::state::VaultSnapshot;
use dioxus::prelude::*;
use vmux_ui::file_icon::TypeIcon;
use vmux_ui::i18n::{TranslationValue, translate, translate_with};

#[component]
pub(super) fn VaultFilesCard(vault: VaultSnapshot) -> Element {
    let cipher = if vault.cipher.is_empty() {
        "AES-256-GCM"
    } else {
        vault.cipher.as_str()
    };
    let pending_summary = if vault.dirty == 0 {
        translate("vault-clean")
    } else {
        translate_with(
            "vault-change-count",
            &[("count", TranslationValue::Number(i64::from(vault.dirty)))],
        )
    };
    let total_shown = vault.pending_paths.len() as u32;
    let total_items = if vault.dirty > 0 {
        vault.dirty
    } else {
        vault.tracked_count
    };
    let remaining = total_items.saturating_sub(total_shown);
    let badge_label = if vault.dirty > 0 {
        translate("vault-file-pending")
    } else {
        translate("vault-file-encrypted")
    };

    rsx! {
        div { class: "space-y-4",
            div { class: "grid grid-cols-3 gap-3",
                div { class: "rounded-lg border border-border/60 bg-card/45 px-4 py-3",
                    div { class: "text-[10px] font-medium uppercase tracking-wider text-muted-foreground/70",
                        {translate("vault-encryption")}
                    }
                    div { class: "mt-1 font-mono text-sm font-semibold text-foreground",
                        "{cipher}"
                    }
                }
                div { class: "rounded-lg border border-border/60 bg-card/45 px-4 py-3",
                    div { class: "text-[10px] font-medium uppercase tracking-wider text-muted-foreground/70",
                        {translate("vault-tracked-files")}
                    }
                    div { class: "mt-1 font-mono text-sm font-semibold tabular-nums text-foreground",
                        "{vault.tracked_count}"
                    }
                }
                div { class: "rounded-lg border border-border/60 bg-card/45 px-4 py-3",
                    div { class: "text-[10px] font-medium uppercase tracking-wider text-muted-foreground/70",
                        {translate("vault-pending-sync")}
                    }
                    div { class: "mt-1 text-sm font-semibold text-foreground",
                        "{pending_summary}"
                    }
                }
            }
            if !vault.pending_paths.is_empty() {
                div { class: "overflow-hidden rounded-lg border border-border/60 bg-card/45",
                    div { class: "flex items-center justify-between border-b border-border/50 px-4 py-2.5",
                        span { class: "text-xs font-medium text-foreground",
                            {translate("vault-synced-files")}
                        }
                        span { class: "font-mono text-[11px] tabular-nums text-muted-foreground/75",
                            "{total_items}"
                        }
                    }
                    div { class: "divide-y divide-border/40",
                        for path in vault.pending_paths {
                            div {
                                key: "{path}",
                                class: "flex items-center justify-between gap-3 px-4 py-2 text-xs",
                                div { class: "flex min-w-0 items-center gap-2.5",
                                    TypeIcon { path: path.clone(), is_dir: false, class: "size-3.5 shrink-0".to_string() }
                                    span { class: "truncate font-mono text-xs text-foreground/90", "{path}" }
                                }
                                span { class: "shrink-0 rounded bg-foreground/[0.05] px-1.5 py-0.5 text-[10px] font-medium text-muted-foreground",
                                    "{badge_label}"
                                }
                            }
                        }
                    }
                    if remaining > 0 {
                        div { class: "border-t border-border/50 px-4 py-2 text-[11px] text-muted-foreground/75",
                            {translate_with(
                                "vault-more-files",
                                &[("count", TranslationValue::Number(i64::from(remaining)))],
                            )}
                        }
                    }
                }
            }
        }
    }
}
