use crate::Result;
use std::collections::HashSet;

pub(crate) struct Graph<'a>(&'a str);

impl<'a> Graph<'a> {
    pub(crate) fn check(tree: &'a str) -> Result<()> {
        Self(tree).packages(
            &[
                "vmux_app",
                "vmux_ecs",
                "vmux_project",
                "vmux_extension",
                "vmux_flex",
                "vmux_layout",
                "vmux_lsp",
            ],
            &[
                "bevy",
                "bevy_cef",
                "bevy_cef_core",
                "vmux_cef",
                "vmux_cef_core",
                "bevy_winit",
                "vmux_profile",
                "vmux_editor",
                "vmux_ui",
                "vmux_pane",
                "wry",
            ],
        )
    }

    pub(crate) fn host(tree: &'a str) -> Result<()> {
        Self(tree).packages(
            &["vmux_app", "vmux_profile"],
            &[
                "bevy",
                "bevy_cef",
                "bevy_cef_core",
                "vmux_cef",
                "vmux_cef_core",
                "bevy_winit",
                "vmux_ecs",
                "vmux_editor",
                "vmux_ui",
                "vmux_layout",
                "vmux_service",
                "vmux_browser",
                "wry",
            ],
        )
    }

    pub(crate) fn pure(tree: &'a str) -> Result<()> {
        Self(tree).packages(
            &["vmux_sdk", "vmux_ecs", "vmux_api", "vmux_artifact"],
            &[
                "bevy_cef",
                "bevy_cef_core",
                "vmux_cef",
                "vmux_cef_core",
                "vmux_cef_bridge",
                "vmux_app",
                "vmux_browser",
                "vmux_layout",
                "vmux_editor",
                "vmux_service",
                "vmux_terminal",
                "vmux_session",
                "vmux_account",
                "vmux_command",
                "vmux_acp",
            ],
        )
    }

    fn packages(&self, required: &[&str], forbidden: &[&str]) -> Result<()> {
        let mut packages = HashSet::new();
        for line in self.0.lines() {
            if let Some(package) = line.split_whitespace().next() {
                packages.insert(package);
            }
        }
        for required in required {
            if !packages.contains(required) {
                return Err(format!("The consumer must exercise SDK package {required}").into());
            }
        }
        for forbidden in forbidden {
            if packages.contains(forbidden) {
                return Err(format!(
                    "Framework consumer links native application dependency {forbidden}"
                )
                .into());
            }
        }
        Ok(())
    }
}
