use vmux_api::chat::ChatToolKind;

use super::ChatTurnProjection;

impl ChatTurnProjection {
    pub(super) fn tool_kind(name: &str, args: &str) -> ChatToolKind {
        let lower = name.to_ascii_lowercase();
        if ChatTurnProjection::is_guardian(name) {
            ChatToolKind::Guardian
        } else if lower.contains("read_file")
            || lower == "read"
            || lower.starts_with("read ")
            || lower.ends_with("readfile")
            || lower.contains("read file")
            || lower.contains("open_file")
            || lower.contains("open file")
        {
            if ChatTurnProjection::arguments_read_skill(args) {
                ChatToolKind::ReadSkill
            } else {
                ChatToolKind::ReadFile
            }
        } else if matches!(lower.as_str(), "edit" | "write")
            || lower.contains("editing file")
            || lower.contains("edited file")
            || lower.contains("write file")
            || lower.contains("apply_patch")
            || lower.contains("edit_file")
            || lower.contains("write_file")
            || lower.contains("multi_edit")
        {
            ChatToolKind::WriteFile
        } else if lower.contains("worktree")
            || lower.contains("workspace")
            || lower == "select_project"
            || lower.contains("repository")
        {
            ChatToolKind::Worktree
        } else if lower.contains("layout")
            || lower.contains("list_spaces")
            || lower.contains("create_space")
            || lower.contains("rename_space")
            || lower.contains("delete_space")
        {
            ChatToolKind::Layout
        } else if lower.contains("screenshot") {
            ChatToolKind::Screenshot
        } else if lower.contains("open_page") || lower.contains("open page") {
            ChatToolKind::OpenPage
        } else if lower.contains("view_image") || lower.contains("view image") {
            ChatToolKind::Image
        } else if lower.contains("browser") || lower.contains("navigate") || lower.contains("web_")
        {
            ChatToolKind::Browser
        } else if lower.contains("grep")
            || lower.contains("search")
            || lower.contains("find")
            || matches!(lower.as_str(), "glob" | "ls")
            || lower.contains("list_files")
            || lower.contains("list_directory")
        {
            ChatToolKind::Search
        } else if lower == "bash"
            || lower.ends_with(".bash")
            || lower.contains("run")
            || lower.contains("exec")
            || lower.contains("command")
            || lower.contains("shell")
            || lower.contains("terminal")
        {
            ChatToolKind::Command
        } else {
            ChatToolKind::Other
        }
    }

    pub(super) fn is_guardian(name: &str) -> bool {
        let lower = name.to_ascii_lowercase();
        lower.contains("guardian")
            || lower.contains("approval")
            || lower == "review"
            || lower.ends_with("_review")
            || lower.ends_with(".review")
            || lower.ends_with(":review")
    }
}
