use std::cmp::Ordering;
use std::fmt;

#[cfg(feature = "ecs")]
use bevy_ecs::prelude::Component;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::context::ValidAttribute;
use super::{Attribute, Context, FlagError, Subject, Value, ValueType};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ecs", derive(Component))]
#[cfg_attr(feature = "ecs", component(immutable))]
#[serde(deny_unknown_fields)]
pub struct Configuration {
    pub value: Value,
    #[serde(default)]
    pub variant: Option<String>,
    #[serde(default)]
    pub rules: Vec<Rule>,
    #[serde(default)]
    pub experiment_generation: Option<String>,
}

impl From<Value> for Configuration {
    fn from(value: Value) -> Self {
        Self {
            value,
            variant: None,
            rules: Vec::new(),
            experiment_generation: None,
        }
    }
}

impl From<bool> for Configuration {
    fn from(value: bool) -> Self {
        Self {
            value: Value::Boolean(value),
            variant: None,
            rules: Vec::new(),
            experiment_generation: None,
        }
    }
}

impl fmt::Display for Configuration {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&serde_json::to_string(self).expect("validated flag configuration"))
    }
}

pub struct LegacyBoolean(pub bool);

impl TryFrom<&Configuration> for LegacyBoolean {
    type Error = &'static str;

    fn try_from(configuration: &Configuration) -> Result<Self, Self::Error> {
        if configuration.variant.is_some()
            || !configuration.rules.is_empty()
            || configuration.experiment_generation.is_some()
        {
            return Err("typed flag cannot use legacy boolean representation");
        }
        match configuration.value {
            Value::Boolean(value) => Ok(Self(value)),
            _ => Err("typed flag cannot use legacy boolean representation"),
        }
    }
}

pub struct ValidConfiguration;

impl TryFrom<&Configuration> for ValidConfiguration {
    type Error = String;

    fn try_from(configuration: &Configuration) -> Result<Self, Self::Error> {
        configuration
            .value
            .validate()
            .map_err(|error| error.to_string())?;
        for identifier in [&configuration.variant, &configuration.experiment_generation] {
            if let Some(value) = identifier
                && (value.is_empty() || value.len() > 128 || value.chars().any(char::is_control))
            {
                return Err("invalid flag variant or experiment generation".into());
            }
        }
        if configuration.rules.len() > 32 {
            return Err("too many targeting rules".into());
        }
        for rule in &configuration.rules {
            ValidRule::try_from((rule, configuration.value.value_type()))?;
        }
        Ok(Self)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rule {
    #[serde(default)]
    pub conditions: Vec<Condition>,
    #[serde(default)]
    pub rollout: Option<Rollout>,
    pub value: Value,
    #[serde(default)]
    pub variant: Option<String>,
}

struct ValidRule;

impl TryFrom<(&Rule, ValueType)> for ValidRule {
    type Error = String;

    fn try_from((rule, expected): (&Rule, ValueType)) -> Result<Self, Self::Error> {
        rule.value.validate().map_err(|error| error.to_string())?;
        if rule.value.value_type() != expected || rule.conditions.len() > 32 {
            return Err("incompatible targeting rule".into());
        }
        if let Some(value) = &rule.variant
            && (value.is_empty() || value.len() > 128 || value.chars().any(char::is_control))
        {
            return Err("invalid flag variant or experiment generation".into());
        }
        for condition in &rule.conditions {
            ValidCondition::try_from(condition)?;
        }
        if let Some(rollout) = &rule.rollout {
            ValidRollout::try_from(rollout).map_err(|error| error.to_string())?;
        }
        Ok(Self)
    }
}

impl From<(&Rule, &Context, &str)> for Match {
    fn from((rule, context, key): (&Rule, &Context, &str)) -> Self {
        let mut missing = false;
        for condition in &rule.conditions {
            match Match::from((condition, context)) {
                Match::Yes => {}
                Match::No => return Match::No,
                Match::MissingContext => missing = true,
            }
        }
        if missing {
            return Match::MissingContext;
        }
        if let Some(rollout) = &rule.rollout
            && !RolloutMatch::from((rollout, key, &context.subject)).0
        {
            return Match::No;
        }
        Match::Yes
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Condition {
    pub attribute: Attribute,
    pub operator: Operator,
    pub values: Vec<Value>,
}

struct ValidCondition;

impl TryFrom<&Condition> for ValidCondition {
    type Error = String;

    fn try_from(condition: &Condition) -> Result<Self, Self::Error> {
        if condition.values.is_empty() || condition.values.len() > 64 {
            return Err("invalid targeting operand count".into());
        }
        if !matches!(condition.operator, Operator::OneOf | Operator::NotOneOf)
            && condition.values.len() != 1
        {
            return Err("targeting operator requires one operand".into());
        }
        for value in &condition.values {
            ValidAttribute::try_from((condition.attribute, value))?;
        }
        if condition.operator == Operator::SemverMatches {
            if condition.attribute != Attribute::AppVersion {
                return Err("semantic-version targeting requires app_version".into());
            }
            let Value::String(requirement) = &condition.values[0] else {
                return Err("semantic-version targeting requires a string".into());
            };
            semver::VersionReq::parse(requirement).map_err(|error| error.to_string())?;
        }
        if matches!(
            condition.operator,
            Operator::Less | Operator::LessOrEqual | Operator::Greater | Operator::GreaterOrEqual
        ) && matches!(condition.values[0], Value::Boolean(_) | Value::Json(_))
        {
            return Err("targeting operand is not ordered".into());
        }
        Ok(Self)
    }
}

impl From<(&Condition, &Context)> for Match {
    fn from((condition, context): (&Condition, &Context)) -> Self {
        let Some(actual) = context.attributes.get(&condition.attribute) else {
            return Match::MissingContext;
        };
        let Some(expected) = condition.values.first() else {
            return Match::No;
        };
        if actual.value_type() != expected.value_type() {
            return Match::MissingContext;
        }
        let matches = match condition.operator {
            Operator::Equal => actual == expected,
            Operator::NotEqual => actual != expected,
            Operator::OneOf => condition.values.contains(actual),
            Operator::NotOneOf => !condition.values.contains(actual),
            Operator::Less
            | Operator::LessOrEqual
            | Operator::Greater
            | Operator::GreaterOrEqual => {
                let ordering = match (actual, expected) {
                    (Value::String(actual), Value::String(expected)) => Some(actual.cmp(expected)),
                    (Value::Integer(actual), Value::Integer(expected)) => {
                        Some(actual.cmp(expected))
                    }
                    (Value::Float(actual), Value::Float(expected)) => actual.partial_cmp(expected),
                    _ => None,
                };
                matches!(
                    (condition.operator, ordering),
                    (Operator::Less, Some(Ordering::Less))
                        | (
                            Operator::LessOrEqual,
                            Some(Ordering::Less | Ordering::Equal)
                        )
                        | (Operator::Greater, Some(Ordering::Greater))
                        | (
                            Operator::GreaterOrEqual,
                            Some(Ordering::Greater | Ordering::Equal)
                        )
                )
            }
            Operator::SemverMatches => {
                let (Value::String(actual), Value::String(expected)) = (actual, expected) else {
                    return Match::MissingContext;
                };
                let Ok(actual) = semver::Version::parse(actual) else {
                    return Match::MissingContext;
                };
                let Ok(expected) = semver::VersionReq::parse(expected) else {
                    return Match::No;
                };
                expected.matches(&actual)
            }
        };
        if matches { Match::Yes } else { Match::No }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Operator {
    Equal,
    NotEqual,
    Less,
    LessOrEqual,
    Greater,
    GreaterOrEqual,
    OneOf,
    NotOneOf,
    SemverMatches,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rollout {
    pub salt: String,
    pub percent: u16,
}

struct ValidRollout;

impl TryFrom<&Rollout> for ValidRollout {
    type Error = FlagError;

    fn try_from(rollout: &Rollout) -> Result<Self, Self::Error> {
        if rollout.salt.is_empty()
            || rollout.salt.len() > 128
            || rollout.salt.chars().any(char::is_control)
            || rollout.percent > 10000
        {
            return Err(FlagError::InvalidRollout);
        }
        Ok(Self)
    }
}

struct RolloutBucket(u16);

impl From<(&Rollout, &str, &Subject)> for RolloutBucket {
    fn from((rollout, key, subject): (&Rollout, &str, &Subject)) -> Self {
        let mut hash = Sha256::new();
        for field in [key, &rollout.salt, <&str>::from(subject.kind), &subject.key] {
            hash.update((field.len() as u64).to_be_bytes());
            hash.update(field.as_bytes());
        }
        let bytes: [u8; 8] = hash.finalize()[..8].try_into().expect("SHA-256 prefix");
        Self((u64::from_be_bytes(bytes) % 10000) as u16)
    }
}

struct RolloutMatch(bool);

impl From<(&Rollout, &str, &Subject)> for RolloutMatch {
    fn from((rollout, key, subject): (&Rollout, &str, &Subject)) -> Self {
        if ValidRollout::try_from(rollout).is_err() || <()>::try_from(subject).is_err() {
            return Self(false);
        }
        Self(RolloutBucket::from((rollout, key, subject)).0 < rollout.percent)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Match {
    Yes,
    No,
    MissingContext,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::flag::SubjectKind;

    #[test]
    fn rollout_matches_fixed_utf8_length_framed_cross_platform_vectors() {
        for (key, salt, kind, subject, expected) in [
            (
                "remote.live",
                "r1",
                SubjectKind::Installation,
                "device-a",
                9036,
            ),
            (
                "remote.live",
                "r1",
                SubjectKind::Installation,
                "ユーザー🖥️",
                6127,
            ),
            ("a", "bc", SubjectKind::Account, "x", 1170),
            ("ab", "c", SubjectKind::Account, "x", 8157),
            (
                "exp.mode",
                "2026-generation",
                SubjectKind::Workspace,
                "w-1",
                8661,
            ),
            (
                "remote.live",
                "r2",
                SubjectKind::Installation,
                "device-a",
                5198,
            ),
        ] {
            let subject = Subject {
                kind,
                key: subject.into(),
            };
            let mut rollout = Rollout {
                salt: salt.into(),
                percent: 0,
            };
            assert_eq!(RolloutBucket::from((&rollout, key, &subject)).0, expected);
            assert!(!RolloutMatch::from((&rollout, key, &subject)).0);
            rollout.percent = expected;
            assert!(!RolloutMatch::from((&rollout, key, &subject)).0);
            rollout.percent = expected + 1;
            assert!(RolloutMatch::from((&rollout, key, &subject)).0);
            rollout.percent = 10000;
            assert!(RolloutMatch::from((&rollout, key, &subject)).0);
        }
    }

    #[test]
    fn typed_rule_decoding_refuses_unknown_operators_attributes_and_coercion() {
        let source = r#"{
            "value":{"Boolean":false},
            "rules":[{"conditions":[{"attribute":"platform","operator":"equal","values":[{"String":"macos"}]}],"value":{"Boolean":true}}]
        }"#;
        let valid: Configuration = serde_json::from_str(source).unwrap();
        ValidConfiguration::try_from(&valid).unwrap();
        for invalid in [
            source.replace("\"equal\"", "\"evaluate_script\""),
            source.replace("\"platform\"", "\"access_token\""),
            source.replace("{\"String\":\"macos\"}", "true"),
        ] {
            assert!(serde_json::from_str::<Configuration>(&invalid).is_err());
        }
        for invalid in [
            source.replace("{\"String\":\"macos\"}", "{\"Boolean\":true}"),
            source.replace(
                "\"value\":{\"Boolean\":true}",
                "\"value\":{\"String\":\"true\"}",
            ),
            source.replace("\"equal\"", "\"semver_matches\""),
        ] {
            let configuration: Configuration = serde_json::from_str(&invalid).unwrap();
            assert!(ValidConfiguration::try_from(&configuration).is_err());
        }
    }
}
