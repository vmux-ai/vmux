#![allow(non_snake_case)]

use dioxus::prelude::*;
use vmux_ui::components::progress::{Progress, ProgressIndicator};
use vmux_ui::hooks::send;
use vmux_ui::i18n::translate;

use crate::state::UpdateStatus;

#[component]
pub(crate) fn UpdateNoticeFooter(phase: UpdateStatus) -> Element {
    let (label, version) = match &phase {
        UpdateStatus::Downloading { version, .. } => {
            (translate("layout-update-downloading"), version.clone())
        }
        UpdateStatus::Installing { version } => {
            (translate("layout-update-installing"), version.clone())
        }
        UpdateStatus::Ready { version } => (translate("layout-update-ready"), version.clone()),
    };
    rsx! {
        div {
            class: "shrink-0 mx-2 mb-2 mt-2 flex flex-col gap-2.5 rounded-md glass px-3 py-2.5 text-foreground",
            div { class: "flex min-w-0 items-center gap-2.5",
                span { class: "inline-block h-2 w-2 shrink-0 rounded-full bg-success" }
                div { class: "min-w-0 flex-1",
                    div { class: "truncate text-ui font-medium leading-tight", "{label}" }
                    div { class: "mt-0.5 truncate text-xs leading-tight text-muted-foreground", "{version}" }
                }
            }
            {match phase {
                UpdateStatus::Downloading { downloaded, total, .. } => rsx! {
                    UpdateProgressBar { downloaded, total }
                },
                UpdateStatus::Installing { .. } => rsx! {
                    UpdateProgressBar { downloaded: 0, total: 0 }
                },
                UpdateStatus::Ready { .. } => rsx! {
                    button {
                        r#type: "button",
                        class: "vmux-primary-action w-full cursor-pointer rounded-md px-2.5 py-1.5 text-ui font-medium",
                        onclick: move |_| {
                            let _ = send(&vmux_api::service::RelaunchRequest);
                        },
                        {translate("layout-restart-update")}
                    }
                },
            }}
        }
    }
}

#[component]
fn UpdateProgressBar(downloaded: u64, total: u64) -> Element {
    rsx! {
        Progress {
            value: (total > 0).then(|| DownloadProgress::from((downloaded, total)).0 as f64),
            ProgressIndicator {  }
        }
    }
}

#[derive(Clone, Copy)]
struct DownloadProgress(u64);

impl From<(u64, u64)> for DownloadProgress {
    fn from((downloaded, total): (u64, u64)) -> Self {
        if total == 0 {
            return Self(0);
        }
        Self((downloaded.saturating_mul(100) / total).min(100))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn download_percentage_clamps_and_handles_zero_total() {
        assert_eq!(DownloadProgress::from((10, 0)).0, 0);
        assert_eq!(DownloadProgress::from((25, 100)).0, 25);
        assert_eq!(DownloadProgress::from((125, 100)).0, 100);
    }
}
