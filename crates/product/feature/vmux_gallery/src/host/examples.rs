use super::Preview;

use crate::Examples;
use vmux_api::command_bar::CommandPaletteAgent;
use vmux_api::mcp::{McpServerEntry, McpServerStatus};
use vmux_api::prompt_media::{PromptComposerAttachment, PromptMediaOption};
use vmux_api::protocol::AcpModeOption;
use vmux_api::session::ModelOptionEntry;
use vmux_api::space::{ProjectBranch, ProjectRow};

impl Preview {
    fn composer_examples(&self) -> Examples {
        let mut examples = Examples::default();
        for (id, title) in [("codex", "Codex"), ("claude", "Claude")] {
            examples.agents.push(CommandPaletteAgent {
                url: id.into(),
                title: title.into(),
                ..Default::default()
            });
        }
        for (id, name) in [("balanced", "Balanced"), ("fast", "Fast")] {
            examples.models.push(ModelOptionEntry {
                id: id.into(),
                name: name.into(),
                description: format!("Example model: {id}"),
            });
        }
        for (id, name) in [("default", "Default"), ("plan", "Plan")] {
            examples.modes.push(AcpModeOption {
                id: id.into(),
                name: name.into(),
                description: Some(format!("Example permission mode: {id}")),
            });
        }
        for (path, label) in [("/example/vmux", "vmux"), ("/example/library", "library")] {
            examples.projects.push(ProjectRow {
                path: path.into(),
                label: label.into(),
                display_path: path.into(),
                branch: "main".into(),
                is_active: path == self.project,
                ..Default::default()
            });
        }
        for branch in ["main", "feature/ui"] {
            examples.branches.push(ProjectBranch {
                branch: branch.into(),
                checkout: "/example/vmux".into(),
                label: branch.into(),
                insertions: 12,
                deletions: 3,
            });
        }
        examples
    }

    pub(super) fn examples(&self) -> Examples {
        let mut examples = self.composer_examples();
        for (name, is_dir) in [("src", true), ("example.rs", false), ("Cargo.toml", false)] {
            examples.files.push(vmux_ecs::event::FileDirEntry {
                name: name.into(),
                path: format!("/example/{name}"),
                is_dir,
            });
        }
        for (name, is_dir) in [("example.rs", false), ("assets", true)] {
            examples.media.push(PromptMediaOption {
                key: name.into(),
                name: name.into(),
                display_path: format!("/example/{name}"),
                label: "RS".into(),
                is_dir,
                ..Default::default()
            });
        }
        if self.has_attachment {
            examples.attachments.push(PromptComposerAttachment {
                key: "example.rs".into(),
                name: "example.rs".into(),
                label: "RS".into(),
                remove_index: Some(0),
                ..Default::default()
            });
        }
        examples.mcp.loaded = true;
        for (id, status) in [
            ("filesystem", McpServerStatus::Available),
            ("search", McpServerStatus::Connected),
            ("calendar", McpServerStatus::AuthenticationRequired),
        ] {
            examples.mcp.servers.push(McpServerEntry {
                id: id.into(),
                name: id.into(),
                description: format!("Example MCP server: {id}"),
                status,
                account: None,
                setup_url: None,
            });
        }
        examples
    }
}
