use std::collections::BTreeSet;

use bevy_ecs::message::{Message, MessageReader};
use bevy_ecs::prelude::*;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum FocusZone {
    Address,
    Privacy,
    Bookmark,
    AgentToolbar,
}

#[derive(Clone, Copy)]
pub(super) struct WorkflowPreset {
    pub id: &'static str,
    pub title: &'static str,
    pub slash: &'static str,
    pub description: &'static str,
    pub tools: &'static [&'static str],
}

pub(super) const WORKFLOWS: &[WorkflowPreset] = &[
    WorkflowPreset {
        id: "note",
        title: "Take note from page",
        slash: "note",
        description: "Analyze the current web page with citations and save a structured Knowledge note.",
        tools: &["browser_read_page", "write_knowledge", "patch_knowledge"],
    },
    WorkflowPreset {
        id: "watch",
        title: "Watch price or availability",
        slash: "watch",
        description: "Track fares, hotel rates, or stock in a Knowledge note and re-check on schedule.",
        tools: &["browser_read_page", "browser_snapshot", "write_knowledge"],
    },
    WorkflowPreset {
        id: "transcript",
        title: "Extract timestamped transcript",
        slash: "transcript",
        description: "Capture lecture key points with clickable [MM:SS] jump links into Knowledge.",
        tools: &["browser_read_page", "write_knowledge"],
    },
];

pub(super) const SEARCH_ENGINES: &[(&str, &str)] = &[
    ("DuckDuckGo", "https://duckduckgo.com/?q="),
    ("Google", "https://www.google.com/search?q="),
    ("Brave", "https://search.brave.com/search?q="),
];

#[derive(Resource, Clone, PartialEq, Eq)]
pub(super) struct AddressBarUiState {
    pub url_text: String,
    pub editing_url: bool,
    pub engine_idx: usize,
    pub privacy_masked: bool,
    pub bookmarked: bool,
    pub pinned: bool,
    pub menu_open: bool,
    pub selected_wf: String,
    pub enabled_tools: BTreeSet<String>,
    pub running_wf: Option<String>,
    pub focus_zone: FocusZone,
}

#[derive(Message, Clone)]
pub(super) enum AddressBarUiEvent {
    SetUrl(String),
    SetEditing(bool),
    SelectEngine(usize),
    TogglePrivacy,
    ToggleBookmark,
    TogglePin,
    ToggleMenu,
    SelectZone(FocusZone),
    SelectWorkflow(&'static str, &'static [&'static str]),
    ToggleTool(String),
    RunWorkflow(String),
    ResetRun,
}

fn handle_address_bar(
    mut events: MessageReader<AddressBarUiEvent>,
    mut state: ResMut<AddressBarUiState>,
) {
    for event in events.read() {
        match event {
            AddressBarUiEvent::SetUrl(val) => state.url_text = val.clone(),
            AddressBarUiEvent::SetEditing(editing) => {
                state.editing_url = *editing;
                if *editing {
                    state.focus_zone = FocusZone::Address;
                }
            }
            AddressBarUiEvent::SelectEngine(idx) => state.engine_idx = *idx,
            AddressBarUiEvent::TogglePrivacy => {
                state.focus_zone = FocusZone::Privacy;
                state.privacy_masked = !state.privacy_masked;
            }
            AddressBarUiEvent::ToggleBookmark => {
                state.focus_zone = FocusZone::Bookmark;
                state.bookmarked = !state.bookmarked;
            }
            AddressBarUiEvent::TogglePin => {
                state.focus_zone = FocusZone::Bookmark;
                state.pinned = !state.pinned;
            }
            AddressBarUiEvent::ToggleMenu => {
                state.focus_zone = FocusZone::AgentToolbar;
                state.menu_open = !state.menu_open;
            }
            AddressBarUiEvent::SelectZone(zone) => {
                state.focus_zone = *zone;
                if *zone == FocusZone::AgentToolbar {
                    state.menu_open = true;
                } else if *zone == FocusZone::Address {
                    state.editing_url = true;
                }
            }
            AddressBarUiEvent::SelectWorkflow(id, tools) => {
                state.selected_wf = (*id).to_string();
                state.enabled_tools = tools.iter().copied().map(str::to_string).collect();
            }
            AddressBarUiEvent::ToggleTool(tool) => {
                if !state.enabled_tools.remove(tool) {
                    state.enabled_tools.insert(tool.clone());
                }
            }
            AddressBarUiEvent::RunWorkflow(label) => state.running_wf = Some(label.clone()),
            AddressBarUiEvent::ResetRun => state.running_wf = None,
        }
    }
}

pub(super) fn setup_address_bar(open_agent_menu: bool, world: &mut World, schedule: &mut Schedule) {
    world.insert_resource(AddressBarUiState {
        url_text: "https://en.wikipedia.org/wiki/Kyoto".to_string(),
        editing_url: false,
        engine_idx: 0,
        privacy_masked: false,
        bookmarked: true,
        pinned: false,
        menu_open: open_agent_menu,
        selected_wf: "note".to_string(),
        enabled_tools: ["browser_read_page", "write_knowledge"]
            .into_iter()
            .map(str::to_string)
            .collect(),
        running_wf: None,
        focus_zone: if open_agent_menu {
            FocusZone::AgentToolbar
        } else {
            FocusZone::Address
        },
    });
    schedule.add_systems(handle_address_bar);
}

pub(super) fn project_address_bar(world: &mut World) -> AddressBarUiState {
    world.resource::<AddressBarUiState>().clone()
}
