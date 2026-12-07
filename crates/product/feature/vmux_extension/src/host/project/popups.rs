use vmux_flex::prelude::Visibility;

use super::super::model::{ExtensionTabSnapshot, ExtensionWindowSnapshot};
use super::ProjectionData;

impl ProjectionData<'_, '_> {
    pub(super) fn append_browser_popups(
        &self,
        windows: &mut [ExtensionWindowSnapshot],
        tabs: &mut Vec<ExtensionTabSnapshot>,
    ) {
        for (metadata, id, host, visibility, loading) in &self.browser_popups {
            if *visibility == Visibility::Hidden
                || !(metadata.url.starts_with("https://") || metadata.url.starts_with("http://"))
            {
                continue;
            }
            let Ok((_, _, window_id, _)) = self.windows.get(host.0) else {
                continue;
            };
            for tab in tabs.iter_mut() {
                if tab.window_id == window_id.0 {
                    tab.active = false;
                    tab.highlighted = false;
                }
            }
            if self.focused_window.entity() == Some(host.0) {
                for window in windows.iter_mut() {
                    window.focused = window.id == window_id.0;
                }
            }
            let index = tabs
                .iter()
                .filter(|tab| tab.window_id == window_id.0)
                .map(|tab| tab.index)
                .max()
                .map_or(0, |index| index.saturating_add(1));
            tabs.push(ExtensionTabSnapshot {
                id: id.0,
                window_id: window_id.0,
                index,
                active: true,
                highlighted: true,
                pinned: false,
                url: metadata.url.clone(),
                title: metadata.title.clone(),
                status: if loading { "loading" } else { "complete" }.into(),
            });
        }
    }
}
