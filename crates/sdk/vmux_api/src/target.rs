use std::error::Error;
use std::fmt;
use std::str::FromStr;

use crate::ProcessId;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TargetSpecError {
    Empty,
    InvalidSyntax(String),
}

impl fmt::Display for TargetSpecError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => formatter.write_str("target cannot be empty"),
            Self::InvalidSyntax(raw) => write!(formatter, "invalid target syntax: {raw}"),
        }
    }
}

impl Error for TargetSpecError {}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TargetSpec {
    pub session: Option<String>,
    pub window: Option<String>,
    pub pane: Option<String>,
}

impl TargetSpec {
    pub fn parse(raw: &str) -> Result<Self, TargetSpecError> {
        Self::try_from(raw)
    }

    pub fn bare_process_id(&self) -> Option<ProcessId> {
        if self.session.is_some() || self.window.is_some() {
            return None;
        }
        self.pane.as_deref()?.parse().ok()
    }

    pub fn is_standalone_object(&self) -> bool {
        self.window.is_none()
            && self.pane.as_deref().is_some_and(|pane| {
                pane.starts_with("pane:")
                    || pane.starts_with("stack:")
                    || pane.parse::<ProcessId>().is_ok()
            })
    }

    fn is_prefixed_id(value: &str, prefix: &str) -> bool {
        value
            .strip_prefix(prefix)
            .is_some_and(|rest| !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit()))
    }

    fn validate_component(
        value: &str,
        allowed_prefixes: &[&str],
        raw: &str,
    ) -> Result<(), TargetSpecError> {
        if !value.contains(':')
            || allowed_prefixes
                .iter()
                .any(|prefix| Self::is_prefixed_id(value, prefix))
        {
            return Ok(());
        }
        Err(TargetSpecError::InvalidSyntax(raw.to_string()))
    }
}

impl FromStr for TargetSpec {
    type Err = TargetSpecError;

    fn from_str(raw: &str) -> Result<Self, Self::Err> {
        Self::try_from(raw)
    }
}

impl TryFrom<&str> for TargetSpec {
    type Error = TargetSpecError;

    fn try_from(raw: &str) -> Result<Self, Self::Error> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Err(TargetSpecError::Empty);
        }
        if trimmed
            .chars()
            .any(|ch| ch.is_control() || ch.is_whitespace())
        {
            return Err(TargetSpecError::InvalidSyntax(raw.to_string()));
        }
        if trimmed.parse::<ProcessId>().is_ok()
            || Self::is_prefixed_id(trimmed, "pane:")
            || Self::is_prefixed_id(trimmed, "stack:")
        {
            return Ok(Self {
                session: None,
                window: None,
                pane: Some(trimmed.to_string()),
            });
        }
        if Self::is_prefixed_id(trimmed, "tab:") {
            return Ok(Self {
                session: None,
                window: Some(trimmed.to_string()),
                pane: None,
            });
        }
        if let Some((left, right)) = trimmed.split_once(':') {
            let session = (!left.is_empty()).then(|| left.to_string());
            if right.is_empty() {
                if session.is_none() {
                    return Err(TargetSpecError::InvalidSyntax(raw.to_string()));
                }
                return Ok(Self {
                    session,
                    window: None,
                    pane: None,
                });
            }
            let (window, pane) = if let Some((win, pn)) = right.split_once('.') {
                if win.is_empty() || pn.is_empty() || pn.contains('.') {
                    return Err(TargetSpecError::InvalidSyntax(raw.to_string()));
                }
                Self::validate_component(win, &["tab:"], raw)?;
                Self::validate_component(pn, &["pane:", "stack:"], raw)?;
                (Some(win.to_string()), Some(pn.to_string()))
            } else {
                Self::validate_component(right, &["tab:"], raw)?;
                (Some(right.to_string()), None)
            };
            return Ok(Self {
                session,
                window,
                pane,
            });
        }
        if let Some((left, pane)) = trimmed.split_once('.') {
            if pane.is_empty() || pane.contains('.') {
                return Err(TargetSpecError::InvalidSyntax(raw.to_string()));
            }
            Self::validate_component(pane, &["pane:", "stack:"], raw)?;
            return Ok(Self {
                session: (!left.is_empty()).then(|| left.to_string()),
                window: None,
                pane: Some(pane.to_string()),
            });
        }
        Ok(Self {
            session: Some(trimmed.to_string()),
            window: None,
            pane: None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_valid_targets_and_rejects_malformed_syntax() {
        assert_eq!(
            TargetSpec::parse("work:1.2").unwrap(),
            TargetSpec {
                session: Some("work".into()),
                window: Some("1".into()),
                pane: Some("2".into()),
            }
        );
        assert_eq!(
            TargetSpec::parse("work:dev").unwrap(),
            TargetSpec {
                session: Some("work".into()),
                window: Some("dev".into()),
                pane: None,
            }
        );
        assert_eq!(
            TargetSpec::parse(":0.1").unwrap(),
            TargetSpec {
                session: None,
                window: Some("0".into()),
                pane: Some("1".into()),
            }
        );
        assert_eq!(
            TargetSpec::parse(".1").unwrap(),
            TargetSpec {
                session: None,
                window: None,
                pane: Some("1".into()),
            }
        );
        assert_eq!(
            TargetSpec::parse("pane:42").unwrap(),
            TargetSpec {
                session: None,
                window: None,
                pane: Some("pane:42".into()),
            }
        );
        assert_eq!(
            TargetSpec::parse("stack:99").unwrap(),
            TargetSpec {
                session: None,
                window: None,
                pane: Some("stack:99".into()),
            }
        );
        assert_eq!(
            TargetSpec::parse("tab:7").unwrap(),
            TargetSpec {
                session: None,
                window: Some("tab:7".into()),
                pane: None,
            }
        );
        let pid = ProcessId::default();
        let parsed_pid = TargetSpec::parse(&pid.to_string()).unwrap();
        assert_eq!(parsed_pid.pane, Some(pid.to_string()));
        assert_eq!(parsed_pid.bare_process_id(), Some(pid));
        assert!(parsed_pid.is_standalone_object());

        for invalid in [
            "", "   ", ":", "work:.0", "work:0.", "a:b:c", "a.b.c", "a b",
        ] {
            assert!(
                TargetSpec::parse(invalid).is_err(),
                "must reject {invalid:?}"
            );
        }
    }
}
