use std::collections::BTreeMap;

use percent_encoding::percent_decode_str;
use url::Url;
use vmux_api::address::PageAddress;
use vmux_api::command_bar::OpenRequest;
use vmux_api::open_target::OpenTarget;
use vmux_api::{BuiltinIcon, VmuxRoute};
use vmux_ui::hooks::{EventListenerError, send};
use vmux_ui::i18n::translate;

use crate::event::ContainerEntry;

use super::VmPage;

#[derive(Clone, PartialEq)]
pub(super) struct Group {
    pub(super) name: String,
    pub(super) entries: Vec<ContainerEntry>,
}

pub(super) struct Catalog<'a>(pub(super) &'a [ContainerEntry]);

impl Catalog<'_> {
    pub(super) fn groups(&self) -> Vec<Group> {
        let mut grouped = BTreeMap::<String, Vec<ContainerEntry>>::new();
        for entry in self.0 {
            grouped
                .entry(entry.project.clone())
                .or_default()
                .push(entry.clone());
        }
        let standalone = grouped.remove("");
        let mut groups = Vec::new();
        for (name, entries) in grouped {
            groups.push(Group { name, entries });
        }
        if let Some(entries) = standalone {
            groups.push(Group {
                name: String::new(),
                entries,
            });
        }
        groups
    }

    pub(super) fn selection(&self, selected: &str) -> String {
        if let Some(project) = selected.strip_prefix("project:") {
            if self.0.iter().any(|entry| entry.project == project) {
                return selected.to_string();
            }
        } else if self.0.iter().any(|entry| entry.id == selected) {
            return selected.to_string();
        }
        String::new()
    }

    pub(super) fn active_default(&self) -> String {
        self.0
            .iter()
            .find(|entry| entry.state == "running")
            .map(|entry| entry.id.clone())
            .unwrap_or_default()
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Level {
    Vm,
    Docker,
    Containers,
}

impl Level {
    pub(super) fn icon(self) -> BuiltinIcon {
        match self {
            Self::Vm => BuiltinIcon::Computer,
            Self::Docker => BuiltinIcon::Docker,
            Self::Containers => BuiltinIcon::Containers,
        }
    }

    pub(super) fn label(self) -> String {
        translate(match self {
            Self::Vm => "container-vm",
            Self::Docker => "container-engine",
            Self::Containers => "container-title",
        })
    }

    pub(super) fn open(self) -> Result<(), EventListenerError> {
        let url = match self {
            Self::Vm => VmPage::url(),
            Self::Docker => VmPage::url_for("docker"),
            Self::Containers => VmPage::url_for("containers"),
        };
        send(&OpenRequest {
            value: url.into(),
            open: Some(OpenTarget::InPlace),
        })
    }

    pub(super) fn of(address: Option<&PageAddress>) -> Self {
        let Some(address) = address else {
            return Self::Containers;
        };
        let Some(route) = VmuxRoute::parse(&address.url) else {
            return Self::Containers;
        };
        if route.is_root() && route.is_host("vm") {
            return Self::Vm;
        }
        if route.is_host("vm") && route.path().trim_end_matches('/') == "/docker" {
            return Self::Docker;
        }
        Self::Containers
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Location {
    pub(super) selection: String,
    pub(super) panel: String,
}

impl Location {
    pub(super) fn parse(value: &str) -> Option<Self> {
        let route = VmuxRoute::parse(value)?.canonicalized();
        let segments: Vec<_> = route.path_segments().collect();
        if route.host() != "vm" {
            return None;
        }
        let (selection, panel) = match segments.as_slice() {
            [] | ["docker"] | ["docker", "containers"] => (String::new(), "info"),
            ["docker", "containers", "groups", group, panel] => (
                format!("project:{}", percent_decode_str(group).decode_utf8().ok()?),
                *panel,
            ),
            ["docker", "containers", "groups", _, "containers", id, panel]
            | ["docker", "containers", id, panel] => ((*id).to_string(), *panel),
            _ => return None,
        };
        if !matches!(panel, "info" | "logs") {
            return None;
        }
        Some(Self {
            selection,
            panel: panel.into(),
        })
    }

    pub(super) fn url(&self, entries: &[ContainerEntry]) -> String {
        let Ok(mut url) = Url::parse("vmux://vm/docker/containers") else {
            return "vmux://vm/docker/containers".into();
        };
        if let Ok(mut path) = url.path_segments_mut() {
            if let Some(group) = self.selection.strip_prefix("project:") {
                path.push("groups").push(group).push(&self.panel);
            } else if !self.selection.is_empty() {
                if let Some(entry) = entries.iter().find(|entry| entry.id == self.selection)
                    && !entry.project.is_empty()
                {
                    path.push("groups").push(&entry.project).push("containers");
                }
                path.push(&self.selection).push(&self.panel);
            }
        }
        url.to_string()
    }

    pub(super) fn open(&self, entries: &[ContainerEntry]) -> Result<(), EventListenerError> {
        send(&OpenRequest {
            value: self.url(entries),
            open: Some(OpenTarget::InPlace),
        })
    }
}
