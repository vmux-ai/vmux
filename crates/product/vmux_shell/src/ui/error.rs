#![allow(non_snake_case)]

use std::marker::PhantomData;

use dioxus::prelude::*;
use vmux_api::error::ErrorPageData;
use vmux_ui::hooks::use_theme;
use vmux_ui::i18n::translate;
use vmux_ui::theme::ThemeUiState;

#[cfg(feature = "host")]
#[vmux_page::page(
    page = "error",
    component = Page,
    states = [ThemeUiState],
    takes = ErrorPageData,
    claims = ErrorPageData
)]
pub struct ErrorPage;

#[component]
pub fn Page() -> Element {
    let _ = PhantomData::<ThemeUiState>;
    use_theme();
    let failure = use_hook(|| try_consume_context::<ErrorPageData>().unwrap_or_default());

    let title = if failure.title_message_id.is_empty() {
        translate("error-title")
    } else {
        translate(&failure.title_message_id)
    };

    rsx! {
        div { class: "flex h-full min-h-0 items-center justify-center bg-background p-10 text-foreground",
            section { class: "max-w-[640px]",
                h1 { class: "mb-3 text-[28px] font-semibold leading-tight", "{title}" }
                if !failure.message.is_empty() {
                    p { class: "text-sm leading-relaxed text-muted-foreground", "{failure.message}" }
                }
                if !failure.url.is_empty() {
                    code { class: "mt-4 block whitespace-pre-wrap break-words rounded-md bg-card p-3 text-sm text-foreground",
                        "{failure.url}"
                    }
                }
            }
        }
    }
}

#[cfg(all(test, feature = "host"))]
mod tests {
    use bevy_app::prelude::*;

    use super::*;

    #[test]
    fn failed_url_is_rendered_by_the_error_page() {
        let mut app = App::new();
        app.add_plugins((
            (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
            ErrorPage::plugin(),
        ));
        let failed = app
            .world_mut()
            .spawn((
                ErrorPageData::default(),
                vmux_ecs::PageMetadata {
                    url: "vmux://start/".into(),
                    ..Default::default()
                },
            ))
            .id();

        app.world_mut().run_schedule(PreStartup);

        let registration = app
            .world_mut()
            .query::<&vmux_page::PageRegistration>()
            .iter(app.world())
            .copied()
            .find(|registration| registration.url == ErrorPage::url())
            .unwrap();
        let entity = app.world().entity(failed);
        let answered = match registration.claim {
            Some(claim) => entity.contains_id(claim),
            None => {
                bool::from(vmux_api::RouteMatch(
                    vmux_api::RoutePattern::from((registration.url, registration.owns_subtree)),
                    "vmux://start/",
                )) || bool::from(vmux_api::RouteMatch(
                    vmux_api::RoutePattern::from((
                        registration.document_url,
                        registration.owns_subtree,
                    )),
                    "vmux://start/",
                ))
            }
        };
        assert!(answered);
    }
}
