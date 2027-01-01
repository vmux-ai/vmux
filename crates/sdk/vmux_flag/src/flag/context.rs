use std::collections::BTreeMap;

#[cfg(feature = "ecs")]
use bevy_ecs::prelude::Component;
use serde::{Deserialize, Serialize};

use crate::serde_map::UniqueMap;

use super::Value;

#[cfg_attr(feature = "ecs", derive(Component))]
pub struct ContextFailure(pub String);

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ecs", derive(Component))]
#[serde(from = "WireContext")]
pub struct Context {
    pub generation: u64,
    pub subject: Subject,
    pub attributes: BTreeMap<Attribute, Value>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WireContext {
    generation: u64,
    subject: Subject,
    attributes: UniqueMap<Attribute, Value>,
}

impl From<WireContext> for Context {
    fn from(wire: WireContext) -> Self {
        Self {
            generation: wire.generation,
            subject: wire.subject,
            attributes: wire.attributes.0,
        }
    }
}

impl From<&str> for Context {
    fn from(key: &str) -> Self {
        Self {
            generation: 0,
            subject: Subject {
                kind: SubjectKind::Installation,
                key: key.into(),
            },
            attributes: BTreeMap::new(),
        }
    }
}

pub struct ValidContext;

impl TryFrom<&Context> for ValidContext {
    type Error = String;

    fn try_from(context: &Context) -> Result<Self, Self::Error> {
        <()>::try_from(&context.subject)?;
        for (attribute, value) in &context.attributes {
            ValidAttribute::try_from((*attribute, value))?;
        }
        Ok(Self)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Subject {
    pub kind: SubjectKind,
    pub key: String,
}

impl TryFrom<&Subject> for () {
    type Error = String;

    fn try_from(subject: &Subject) -> Result<Self, Self::Error> {
        if subject.key.is_empty()
            || subject.key.len() > 256
            || subject.key.chars().any(char::is_control)
        {
            return Err("invalid targeting subject".into());
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SubjectKind {
    Installation,
    Device,
    Account,
    Workspace,
    Project,
    Session,
}

impl From<SubjectKind> for &'static str {
    fn from(kind: SubjectKind) -> Self {
        match kind {
            SubjectKind::Installation => "installation",
            SubjectKind::Device => "device",
            SubjectKind::Account => "account",
            SubjectKind::Workspace => "workspace",
            SubjectKind::Project => "project",
            SubjectKind::Session => "session",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Attribute {
    Account,
    Workspace,
    Project,
    Session,
    Installation,
    Device,
    Platform,
    AppVersion,
    AppBuild,
    EntitlementTier,
    Entitled,
}

pub(super) struct ValidAttribute;

impl TryFrom<(Attribute, &Value)> for ValidAttribute {
    type Error = String;

    fn try_from((attribute, value): (Attribute, &Value)) -> Result<Self, Self::Error> {
        let valid = match (attribute, value) {
            (Attribute::AppBuild, Value::Integer(build)) => *build >= 0,
            (Attribute::Entitled, Value::Boolean(_)) => true,
            (Attribute::AppBuild | Attribute::Entitled, _) => false,
            (_, Value::String(text)) => {
                !text.is_empty() && text.len() <= 256 && !text.chars().any(char::is_control)
            }
            _ => false,
        };
        if !valid {
            return Err(format!("invalid targeting attribute {attribute:?}"));
        }
        Ok(Self)
    }
}
