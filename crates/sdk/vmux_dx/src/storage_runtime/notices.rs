use std::path::Path;

use bevy_ecs::prelude::*;

use super::IoWriter;

impl IoWriter<'_, '_> {
    pub(super) fn notice(&mut self, root: Entity, tone: crate::tui::NoticeTone, text: String) {
        self.notices.write(crate::tui::Notice {
            root: Some(root),
            tone,
            text,
        });
    }

    pub(super) fn removal_notice(
        &mut self,
        root: Entity,
        path: &Path,
        apply: bool,
        artifact: bool,
        dep_file: bool,
    ) {
        let text = if !apply {
            if dep_file {
                return;
            }
            format!("Build storage: would remove {}", path.display())
        } else if artifact {
            format!("Build storage: removing old local app {}", path.display())
        } else if !dep_file {
            format!("Build storage: removing {}", path.display())
        } else {
            return;
        };
        self.notice(root, crate::tui::NoticeTone::Stdout, text);
    }
}
