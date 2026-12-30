#![allow(non_snake_case)]

use std::marker::PhantomData;

use bevy_app::{App, Plugin};
use dioxus::prelude::*;
use vmux_contract::git_url::{GIT_PAGE_URL, GitFeature, LEGACY_GIT_PAGE_URL, PROJECTS_PAGE_URL};
use vmux_ecs::page::{HostedPage, PageManifestPlugin, PrewarmPage};
use vmux_git::{CommandInvocation, GIT_COMMAND_IDS, GitReviewPlugin, RouteCodec, UiRoutes};
use vmux_manifest::command::MappedCommandPlugin;
use vmux_manifest::manifest::ManifestPlugin;

#[vmux_page::page(
    owner = GitFeature,
    component = GitPageView,
    document_url = "git://git/",
    states = [
        vmux_api::address::PageAddressUiState,
        vmux_ui::theme::ThemeUiState,
        vmux_git::state::RepositoryUiState,
        vmux_git::review::ReviewUiState,
        vmux_api::annotation::AnnotationUiState,
        vmux_api::input::KeyClaimsUiState,
        vmux_api::page_location::PageLocationUiState
    ],
    subtree
)]
pub(crate) struct GitPage;

#[component]
fn GitPageView() -> Element {
    rsx! {
        vmux_git::ui::Page {
            routes: UiRoutes {
                root_url: GIT_PAGE_URL,
                scheme: "git",
            },
        }
    }
}

pub struct GitPlugin;

impl Plugin for GitPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            ManifestPlugin::new(GitFeature::MANIFEST),
            GitReviewPlugin {
                routes: RouteCodec {
                    scheme: "git",
                    legacy_prefix: Some(LEGACY_GIT_PAGE_URL),
                    attached_prefixes: &[PROJECTS_PAGE_URL],
                },
            },
            GitPage::plugin(),
            MappedCommandPlugin::<CommandInvocation, GitFeature> {
                ids: GIT_COMMAND_IDS,
                map: |invocation| {
                    Some(CommandInvocation {
                        page: invocation.caller,
                        id: invocation.id.clone(),
                    })
                },
                owner: PhantomData,
            },
            PageManifestPlugin::new(GitPage::manifest())
                .hosted(HostedPage::subtree(GIT_PAGE_URL, "Git"))
                .alias(HostedPage::subtree(LEGACY_GIT_PAGE_URL, "Git"))
                .prewarm(PrewarmPage::host("git", GIT_PAGE_URL, "Git", 1)),
        ));
    }
}
