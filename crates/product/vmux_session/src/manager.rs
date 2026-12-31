use vmux_ui::i18n::{TranslationValue, translate, translate_humanized, translate_with};

pub use vmux_contract::session::state::ManagerUiState;
pub use vmux_contract::session::state::ManagerUiState as ManagerPresentation;
pub use vmux_contract::session::summary::{
    SessionFilter, SessionFilterPresentation, StageGroup, StageSummary, UpdatedComparison,
    UpdatedFilter,
};

pub(crate) struct SessionFilterOps<'a> {
    pub(crate) filter: &'a SessionFilter,
    pub(crate) stages: &'a [StageSummary],
}

impl From<SessionFilterOps<'_>> for SessionFilterPresentation {
    fn from(SessionFilterOps { filter, stages }: SessionFilterOps<'_>) -> Self {
        match filter {
            SessionFilter::Current => Self {
                label: translate("session-stage-active"),
                dot: "bg-success".to_string(),
            },
            SessionFilter::Stage(id) => {
                let name = stages
                    .iter()
                    .find(|stage| stage.id == *id)
                    .map(|stage| translate_humanized(&stage.name))
                    .unwrap_or_else(|| {
                        if id == "stale" {
                            translate("sessions-stale")
                        } else {
                            translate_humanized(id)
                        }
                    });
                Self {
                    label: format!("{} · {name}", translate("common-status")),
                    dot: match id.as_str() {
                        "in_progress" => "bg-warning",
                        "stale" => "bg-muted-foreground/55",
                        "in_review" => "bg-violet-400",
                        "done" => "bg-success",
                        "canceled" => "bg-muted-foreground/45",
                        _ => "bg-primary/75",
                    }
                    .to_string(),
                }
            }
            SessionFilter::Archived => Self {
                label: format!(
                    "{} · {}",
                    translate("common-status"),
                    translate("common-archived")
                ),
                dot: String::new(),
            },
            SessionFilter::Agent(agent) => Self {
                label: format!("{} · {agent}", translate("resume-column-agent")),
                dot: String::new(),
            },
            SessionFilter::Project(project) => Self {
                label: format!(
                    "{} · {}",
                    translate("resume-column-project"),
                    std::path::Path::new(project)
                        .file_name()
                        .and_then(|name| name.to_str())
                        .unwrap_or(project)
                ),
                dot: String::new(),
            },
            SessionFilter::Updated(updated) => Self {
                label: format!(
                    "{} · {} · {}",
                    translate("common-updated"),
                    String::from(UpdatedComparisonOps(updated.comparison)),
                    if updated.comparison == UpdatedComparison::Within {
                        translate_with(
                            "common-days-value",
                            &[(
                                "count",
                                TranslationValue::Number(
                                    updated.value_label.parse().unwrap_or_default(),
                                ),
                            )],
                        )
                    } else {
                        updated.value_label.clone()
                    }
                ),
                dot: String::new(),
            },
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct UpdatedComparisonOps(pub(crate) UpdatedComparison);

impl From<UpdatedComparisonOps> for String {
    fn from(comparison: UpdatedComparisonOps) -> Self {
        translate(match comparison.0 {
            UpdatedComparison::Before => "common-before",
            UpdatedComparison::OnOrBefore => "common-on-or-before",
            UpdatedComparison::After => "common-after",
            UpdatedComparison::OnOrAfter => "common-on-or-after",
            UpdatedComparison::Within => "common-within",
        })
    }
}
