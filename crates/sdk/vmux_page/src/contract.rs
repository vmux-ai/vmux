use bevy_app::{App, Plugin, PreStartup};
use bevy_ecs::prelude::Commands;

use crate::Page;

pub struct PageContractPlugin {
    page: &'static Page,
    aliases: Vec<&'static Page>,
}

impl PageContractPlugin {
    pub fn for_page(page: &'static Page) -> Self {
        Self {
            page,
            aliases: Vec::new(),
        }
    }

    pub fn with_alias(mut self, page: &'static Page) -> Self {
        self.aliases.push(page);
        self
    }
}

impl Plugin for PageContractPlugin {
    fn build(&self, app: &mut App) {
        let mut pages = Vec::with_capacity(1 + self.aliases.len());
        pages.push(self.page);
        pages.extend_from_slice(&self.aliases);
        for &page in &pages {
            if let Some(install) = page.contract {
                install(app);
            }
        }
        app.add_systems(PreStartup, move |mut commands: Commands| {
            let mut document_urls = Vec::new();
            for &page in &pages {
                commands.spawn(vmux_api::UiEventPermissions::from(page));
                let doc_url = page.document_url.unwrap_or(page.url);
                if doc_url != page.url && !document_urls.contains(&doc_url) {
                    document_urls.push(doc_url);
                    commands.spawn(vmux_api::UiEventPermissions {
                        url: doc_url,
                        owns_subtree: page.owns_subtree,
                        permissions: page.permissions,
                    });
                }
            }
        });
    }

    fn is_unique(&self) -> bool {
        false
    }
}
