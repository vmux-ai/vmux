use std::collections::BTreeMap;

use percent_encoding::percent_decode_str;
use url::Url;
use vmux_api::{BuiltinIcon, CanonicalRoute, VmuxRoute};
use vmux_ui::i18n::translate;

use crate::Entry;

use super::callbacks::Routes;

#[derive(Clone, PartialEq)]
pub(super) struct Group {
    pub(super) name: String,
    pub(super) entries: Vec<Entry>,
}

pub(super) struct Catalog(pub(super) Vec<Group>);

impl From<&[Entry]> for Catalog {
    fn from(entries: &[Entry]) -> Self {
        let mut grouped = BTreeMap::<String, Vec<Entry>>::new();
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
pub enum Level {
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

impl From<(Option<&str>, Routes)> for Level {
    fn from((url, routes): (Option<&str>, Routes)) -> Self {
        let Some(url) = url else {
            return Self::Containers;
        };
        let Ok(route) = VmuxRoute::try_from(url) else {
            return Self::Containers;
        };
        let Ok(vm_url) = Url::parse(routes.vm) else {
            return Self::Containers;
        };
        let Ok(docker_url) = Url::parse(routes.docker) else {
            return Self::Containers;
        };
        if route.as_ref().host_str() == vm_url.host_str() && route.as_ref().path() == vm_url.path()
        {
            return Self::Vm;
        }
        if route.as_ref().host_str() == docker_url.host_str()
            && route.as_ref().path().trim_end_matches('/')
                == docker_url.path().trim_end_matches('/')
        {
            return Self::Docker;
        }
        Self::Containers
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Location {
    pub selection: String,
    pub project: String,
    pub panel: String,
}

impl From<(String, String, &[Entry])> for Location {
    fn from((selection, panel, entries): (String, String, &[Entry])) -> Self {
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

impl TryFrom<(&str, Routes)> for Location {
    type Error = ();

    fn try_from((value, routes): (&str, Routes)) -> Result<Self, Self::Error> {
        let route = VmuxRoute::from(CanonicalRoute(&VmuxRoute::try_from(value).map_err(|_| ())?));
        let segments = Vec::<&str>::from(&route);
        let vm_url = Url::parse(routes.vm).map_err(|_| ())?;
        if route.as_ref().host_str() != vm_url.host_str() {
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

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocationUrl(pub String);

impl From<(&Location, Routes)> for LocationUrl {
    fn from((location, routes): (&Location, Routes)) -> Self {
        let Ok(mut url) = Url::parse(routes.containers) else {
            return Self(routes.containers.to_string());
        };
        if let Ok(mut path) = url.path_segments_mut() {
            if let Some(group) = location.selection.strip_prefix("project:") {
                path.push("groups").push(group).push(&location.panel);
            } else if !location.selection.is_empty() {
                if !location.project.is_empty() {
                    path.push("groups")
                        .push(&location.project)
                        .push("containers");
                }
                path.push(&location.selection).push(&location.panel);
            }
        }
        Self(url.into())
    }
}
