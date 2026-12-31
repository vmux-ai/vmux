use std::collections::BTreeMap;
use std::fmt;
use std::str::FromStr;

use percent_encoding::percent_decode_str;
use url::Url;
use vmux_api::address::PageAddress;
use vmux_api::{BuiltinIcon, CanonicalRoute, VmuxRoute};
use vmux_ui::i18n::translate;

use crate::event::ContainerEntry;

#[derive(Clone, PartialEq)]
pub(super) struct Group {
    pub(super) name: String,
    pub(super) entries: Vec<ContainerEntry>,
}

pub(super) struct Catalog(pub(super) Vec<Group>);

impl From<&[ContainerEntry]> for Catalog {
    fn from(entries: &[ContainerEntry]) -> Self {
        let mut grouped = BTreeMap::<String, Vec<ContainerEntry>>::new();
        for entry in entries {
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
        Self(groups)
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Level {
    Vm,
    Docker,
    Containers,
}

impl From<Level> for BuiltinIcon {
    fn from(level: Level) -> Self {
        match level {
            Level::Vm => Self::Computer,
            Level::Docker => Self::Docker,
            Level::Containers => Self::Containers,
        }
    }
}

impl From<Level> for String {
    fn from(level: Level) -> Self {
        translate(match level {
            Level::Vm => "container-vm",
            Level::Docker => "container-engine",
            Level::Containers => "container-title",
        })
    }
}

impl From<Option<&PageAddress>> for Level {
    fn from(address: Option<&PageAddress>) -> Self {
        let Some(address) = address else {
            return Self::Containers;
        };
        let Ok(route) = VmuxRoute::try_from(address.url.as_str()) else {
            return Self::Containers;
        };
        if route.as_ref().path() == "/" && route.as_ref().host_str() == Some("vm") {
            return Self::Vm;
        }
        if route.as_ref().host_str() == Some("vm")
            && route.as_ref().path().trim_end_matches('/') == "/docker"
        {
            return Self::Docker;
        }
        Self::Containers
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Location {
    pub(super) selection: String,
    pub(super) project: String,
    pub(super) panel: String,
}

impl From<(String, String, &[ContainerEntry])> for Location {
    fn from((selection, panel, entries): (String, String, &[ContainerEntry])) -> Self {
        let project = if selection.starts_with("project:") || selection.is_empty() {
            String::new()
        } else {
            entries
                .iter()
                .find(|entry| entry.id == selection)
                .map(|entry| entry.project.clone())
                .unwrap_or_default()
        };
        Self {
            selection,
            project,
            panel,
        }
    }
}

impl FromStr for Location {
    type Err = ();

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        let route = VmuxRoute::from(CanonicalRoute(&VmuxRoute::try_from(value).map_err(|_| ())?));
        let segments = Vec::<&str>::from(&route);
        if route.as_ref().host_str() != Some("vm") {
            return Err(());
        }
        let (selection, project, panel) = match segments.as_slice() {
            [] | ["docker"] | ["docker", "containers"] => (String::new(), String::new(), "info"),
            ["docker", "containers", "groups", group, panel] => (
                format!(
                    "project:{}",
                    percent_decode_str(group).decode_utf8().map_err(|_| ())?
                ),
                String::new(),
                *panel,
            ),
            [
                "docker",
                "containers",
                "groups",
                group,
                "containers",
                id,
                panel,
            ] => (
                (*id).to_string(),
                percent_decode_str(group)
                    .decode_utf8()
                    .map_err(|_| ())?
                    .into_owned(),
                *panel,
            ),
            ["docker", "containers", id, panel] => ((*id).to_string(), String::new(), *panel),
            _ => return Err(()),
        };
        if !matches!(panel, "info" | "logs") {
            return Err(());
        }
        Ok(Self {
            selection,
            project,
            panel: panel.into(),
        })
    }
}

impl fmt::Display for Location {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Ok(mut url) = Url::parse("vmux://vm/docker/containers") else {
            return f.write_str("vmux://vm/docker/containers");
        };
        if let Ok(mut path) = url.path_segments_mut() {
            if let Some(group) = self.selection.strip_prefix("project:") {
                path.push("groups").push(group).push(&self.panel);
            } else if !self.selection.is_empty() {
                if !self.project.is_empty() {
                    path.push("groups").push(&self.project).push("containers");
                }
                path.push(&self.selection).push(&self.panel);
            }
        }
        f.write_str(url.as_str())
    }
}
