use dioxus::prelude::*;
use vmux_project::contract::{ProjectCollectionViewRequest, ProjectEntry};
use vmux_ui::components::filter::{FilterMenu, FilterOption};
use vmux_ui::components::manager::ManagerView;
use vmux_ui::i18n::translate;

#[derive(Clone, PartialEq)]
pub(super) struct ProjectPresentation {
    pub entries: Vec<ProjectEntry>,
    pub selected_filters: Vec<ProjectFilterPresentation>,
    pub filter_requested: bool,
    pub filter_needle: String,
}

impl ProjectPresentation {
    pub(super) fn new(entries: &[ProjectEntry], query: &str, filters: &[ProjectFilter]) -> Self {
        let filter_requested = query.starts_with('#');
        let filter_needle = query
            .strip_prefix('#')
            .unwrap_or_default()
            .trim()
            .to_ascii_lowercase();
        let search = if filter_requested {
            String::new()
        } else {
            query.trim().to_ascii_lowercase()
        };
        let entries = entries
            .iter()
            .filter(|entry| {
                let matches_filters = if filters.is_empty() {
                    !entry.archived
                } else {
                    filters.iter().all(|filter| match filter {
                        ProjectFilter::Archived => entry.archived,
                    })
                };
                let matches_search = search.is_empty()
                    || entry.name.to_ascii_lowercase().contains(&search)
                    || entry.source.to_ascii_lowercase().contains(&search)
                    || entry.path.to_ascii_lowercase().contains(&search)
                    || entry.branch.to_ascii_lowercase().contains(&search);
                matches_search && matches_filters
            })
            .cloned()
            .collect();
        Self {
            entries,
            selected_filters: filters
                .iter()
                .copied()
                .map(ProjectFilterPresentation::from)
                .collect(),
            filter_requested,
            filter_needle,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ProjectFilter {
    Archived,
}

impl ProjectFilter {
    pub(super) fn selected(filters: &[Self]) -> Option<Self> {
        filters.first().copied()
    }

    pub(super) fn select(filters: &mut Vec<Self>, filter: Option<Self>) {
        filters.clear();
        if let Some(filter) = filter {
            filters.push(filter);
        }
    }

    pub(super) fn label(self) -> String {
        translate(match self {
            Self::Archived => "project-archived",
        })
    }

    pub(super) fn count(self, entries: &[ProjectEntry]) -> usize {
        entries
            .iter()
            .filter(|entry| match self {
                Self::Archived => entry.archived,
            })
            .count()
    }
}

impl From<ProjectFilter> for ProjectFilterPresentation {
    fn from(filter: ProjectFilter) -> Self {
        Self {
            label: filter.label(),
            dot: match filter {
                ProjectFilter::Archived => "bg-muted-foreground".to_string(),
            },
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct ViewPreference(pub(super) vmux_ecs::CollectionView);

impl From<ViewPreference> for ManagerView {
    fn from(value: ViewPreference) -> Self {
        match value.0 {
            vmux_ecs::CollectionView::List => Self::List,
            vmux_ecs::CollectionView::Grid => Self::Grid,
        }
    }
}

impl From<ManagerView> for ViewPreference {
    fn from(view: ManagerView) -> Self {
        Self(match view {
            ManagerView::List => vmux_ecs::CollectionView::List,
            ManagerView::Grid => vmux_ecs::CollectionView::Grid,
        })
    }
}

impl From<ViewPreference> for ProjectCollectionViewRequest {
    fn from(value: ViewPreference) -> Self {
        Self { view: value.0 }
    }
}

#[derive(Clone, PartialEq, Eq)]
pub(super) struct ProjectFilterPresentation {
    pub label: String,
    pub dot: String,
}

#[component]
pub(super) fn ProjectFilterMenu(
    entries: Vec<ProjectEntry>,
    needle: String,
    onselect: EventHandler<ProjectFilter>,
) -> Element {
    let options = [ProjectFilter::Archived];
    rsx! {
        FilterMenu { title: translate("common-filter"),
            for filter in options {
                if needle.is_empty() || filter.label().to_ascii_lowercase().contains(&needle) {
                    FilterOption {
                        key: "project-filter-{filter:?}",
                        label: ProjectFilterPresentation::from(filter).label,
                        dot: ProjectFilterPresentation::from(filter).dot,
                        trailing: filter.count(&entries).to_string(),
                        onclick: move |_| onselect.call(filter),
                    }
                }
            }
        }
    }
}
