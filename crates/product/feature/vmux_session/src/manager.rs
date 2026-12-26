use chrono::{Duration, Local, NaiveDate, TimeZone};
use vmux_ui::i18n::{TranslationValue, translate, translate_humanized, translate_with};

pub use vmux_contract::session::state::ManagerUiState;
pub use vmux_contract::session::state::ManagerUiState as ManagerPresentation;
pub use vmux_contract::session::summary::{
    SessionFilter, SessionFilterPresentation, StageGroup, StageSummary, UpdatedComparison,
    UpdatedFilter,
};

pub(crate) struct SessionFilterOps<'a>(pub(crate) &'a SessionFilter);

impl SessionFilterOps<'_> {
    pub(crate) fn presentation(self, stages: &[StageSummary]) -> SessionFilterPresentation {
        match self.0 {
            SessionFilter::Current => SessionFilterPresentation {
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
                SessionFilterPresentation {
                    label: format!("{} · {name}", translate("common-status")),
                    dot: StageGroup::dot(id).to_string(),
                }
            }
            SessionFilter::Archived => SessionFilterPresentation {
                label: format!(
                    "{} · {}",
                    translate("common-status"),
                    translate("common-archived")
                ),
                dot: String::new(),
            },
            SessionFilter::Agent(agent) => SessionFilterPresentation {
                label: format!("{} · {agent}", translate("resume-column-agent")),
                dot: String::new(),
            },
            SessionFilter::Project(project) => SessionFilterPresentation {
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
            SessionFilter::Updated(updated) => SessionFilterPresentation {
                label: format!(
                    "{} · {} · {}",
                    translate("common-updated"),
                    UpdatedComparisonOps(updated.comparison).label(),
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

impl UpdatedComparisonOps {
    pub(crate) fn label(self) -> String {
        translate(match self.0 {
            UpdatedComparison::Before => "common-before",
            UpdatedComparison::OnOrBefore => "common-on-or-before",
            UpdatedComparison::After => "common-after",
            UpdatedComparison::OnOrAfter => "common-on-or-after",
            UpdatedComparison::Within => "common-within",
        })
    }

    pub(crate) fn detail(self) -> String {
        match self.0 {
            UpdatedComparison::Before => "<",
            UpdatedComparison::OnOrBefore => "≤",
            UpdatedComparison::After => ">",
            UpdatedComparison::OnOrAfter => "≥",
            UpdatedComparison::Within => "",
        }
        .to_string()
    }

    pub(crate) fn parse_date(self, value: &str) -> Option<UpdatedFilter> {
        let date = NaiveDate::parse_from_str(value, "%Y-%m-%d").ok()?;
        let start = Local
            .from_local_datetime(&date.and_hms_opt(0, 0, 0)?)
            .earliest()?
            .timestamp_millis();
        let next = Local
            .from_local_datetime(&date.succ_opt()?.and_hms_opt(0, 0, 0)?)
            .earliest()?
            .timestamp_millis();
        let threshold = match self.0 {
            UpdatedComparison::Before | UpdatedComparison::OnOrAfter => start,
            UpdatedComparison::OnOrBefore | UpdatedComparison::After => next,
            UpdatedComparison::Within => return None,
        };
        Some(UpdatedFilter {
            comparison: self.0,
            threshold,
            value_label: value.to_string(),
        })
    }

    pub(crate) fn within(days: u64) -> Option<UpdatedFilter> {
        if days == 0 {
            return None;
        }
        let duration = Duration::try_days(days.try_into().ok()?)?;
        Some(UpdatedFilter {
            comparison: UpdatedComparison::Within,
            threshold: vmux_ecs::UnixMillis::now().0 - duration.num_milliseconds(),
            value_label: days.to_string(),
        })
    }
}
