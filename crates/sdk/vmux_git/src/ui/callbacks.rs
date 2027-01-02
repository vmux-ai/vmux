use dioxus::prelude::EventHandler;

use crate::event::GitCatalog;
use crate::review::ReviewDraftComment;
use crate::state::{BranchCollection, Panel};

#[derive(Clone, Copy, Default, PartialEq)]
pub struct DiffCallbacks {
    pub on_retry: EventHandler<()>,
    pub on_next: EventHandler<(u64, u64)>,
    pub on_seek: EventHandler<(u64, u64, String)>,
    pub on_reveal: EventHandler<(u64, u64, u32, u32)>,
    pub on_hunk: EventHandler<(String, String, Vec<u8>, u32, bool)>,
}

#[derive(Clone, Copy, Default, PartialEq)]
pub struct Callbacks {
    pub diff: DiffCallbacks,
    pub on_panel_select: EventHandler<Panel>,
    pub on_shortcut_help: EventHandler<bool>,
    pub on_file_select: EventHandler<Vec<u8>>,
    pub on_branch_file_select: EventHandler<Vec<u8>>,
    pub on_branch_files_next: EventHandler<()>,
    pub on_branch_files_retry: EventHandler<()>,
    pub on_catalog_next: EventHandler<GitCatalog>,
    pub on_catalog_retry: EventHandler<GitCatalog>,
    pub on_branch_collection_select: EventHandler<BranchCollection>,
    pub on_branch_select: EventHandler<String>,
    pub on_commit_select: EventHandler<String>,
    pub on_branch_diff_select: EventHandler<()>,
    pub on_stash_select: EventHandler<String>,
    pub on_discard_file: EventHandler<Vec<u8>>,
    pub on_branch_prompt_close: EventHandler<()>,
    pub on_branch_draft: EventHandler<String>,
    pub on_branch_submit: EventHandler<()>,
    pub on_commit_draft: EventHandler<String>,
    pub on_commit_submit: EventHandler<()>,
    pub on_open_repository: EventHandler<(String, String, String, String, u64)>,
    pub on_repository_picker: EventHandler<String>,
    pub on_stage: EventHandler<(String, String, Vec<u8>)>,
    pub on_unstage: EventHandler<(String, String, Vec<u8>)>,
    pub on_push: EventHandler<String>,
    pub on_stage_all: EventHandler<String>,
    pub on_amend: EventHandler<String>,
    pub on_checkout_commit: EventHandler<(String, String)>,
    pub on_cherry_pick: EventHandler<(String, String)>,
    pub on_create_branch: EventHandler<(String, String, String)>,
    pub on_revert: EventHandler<(String, String)>,
    pub on_stash_drop: EventHandler<(String, String)>,
    pub on_stash_pop: EventHandler<(String, String)>,
    pub on_stash_push: EventHandler<String>,
    pub on_review_toggle: EventHandler<()>,
    pub on_review_sync: EventHandler<(String, String)>,
    pub on_review_draft_add: EventHandler<(String, u32, String, String)>,
    pub on_review_draft_remove: EventHandler<u64>,
    pub on_review_draft_clear: EventHandler<()>,
    pub on_review_submit: EventHandler<(String, String, String, String, Vec<ReviewDraftComment>)>,
}
