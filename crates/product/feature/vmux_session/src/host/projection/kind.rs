use vmux_api::chat::ChatToolKind;

use super::paths::ToolArgumentPaths;

#[derive(Clone, Copy)]
pub(super) struct ToolDescriptor<'a> {
    pub(super) name: &'a str,
    pub(super) args: &'a str,
}

impl From<ToolDescriptor<'_>> for ChatToolKind {
    fn from(descriptor: ToolDescriptor<'_>) -> Self {
        let lower = descriptor.name.to_ascii_lowercase();
        let guardian = lower.contains("guardian")
            || lower.contains("approval")
            || lower == "review"
            || lower.ends_with("_review")
            || lower.ends_with(".review")
            || lower.ends_with(":review");
        if guardian {
            Self::Guardian
        } else if lower.contains("read_file")
            || lower == "read"
            || lower.starts_with("read ")
            || lower.ends_with("readfile")
            || lower.contains("read file")
            || lower.contains("open_file")
            || lower.contains("open file")
        {
            if ToolArgumentPaths(descriptor.args).reads_skill() {
                Self::ReadSkill
            } else {
                Self::ReadFile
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
            Self::WriteFile
        } else if lower.contains("worktree")
            || lower.contains("workspace")
            || lower == "select_project"
            || lower.contains("repository")
        {
            Self::Worktree
        } else if lower.contains("layout")
            || lower.contains("list_spaces")
            || lower.contains("create_space")
            || lower.contains("rename_space")
            || lower.contains("delete_space")
        {
            Self::Layout
        } else if lower.contains("screenshot") {
            Self::Screenshot
        } else if lower.contains("open_page") || lower.contains("open page") {
            Self::OpenPage
        } else if lower.contains("view_image") || lower.contains("view image") {
            Self::Image
        } else if lower.contains("browser") || lower.contains("navigate") || lower.contains("web_")
        {
            Self::Browser
        } else if lower.contains("grep")
            || lower.contains("search")
            || lower.contains("find")
            || matches!(lower.as_str(), "glob" | "ls")
            || lower.contains("list_files")
            || lower.contains("list_directory")
        {
            Self::Search
        } else if lower == "bash"
            || lower.ends_with(".bash")
            || lower.contains("run")
            || lower.contains("exec")
            || lower.contains("command")
            || lower.contains("shell")
            || lower.contains("terminal")
        {
            Self::Command
        } else {
            Self::Other
        }
    }
}
