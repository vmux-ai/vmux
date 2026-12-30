#[cfg(feature = "ecs")]
use bevy_ecs::prelude::Component;
use serde::{Deserialize, Serialize};

use super::{Subject, Value};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ecs", derive(Component))]
#[cfg_attr(feature = "ecs", component(immutable))]
#[serde(deny_unknown_fields)]
pub struct Assignment {
    pub environment: String,
    pub generation: String,
    pub flag: String,
    pub subject: Subject,
    pub value: Value,
    pub variant: Option<String>,
}

#[cfg(feature = "cache")]
pub(crate) struct ValidatedAssignment;

#[cfg(feature = "cache")]
impl TryFrom<&Assignment> for ValidatedAssignment {
    type Error = String;

    fn try_from(assignment: &Assignment) -> Result<Self, Self::Error> {
        for (value, limit) in [
            (&assignment.environment, 64),
            (&assignment.generation, 128),
            (&assignment.flag, 128),
        ] {
            if value.is_empty() || value.len() > limit || value.chars().any(char::is_control) {
                return Err("invalid experiment assignment identity".into());
            }
        }
        <()>::try_from(&assignment.subject)?;
        assignment
            .value
            .validate()
            .map_err(|error| error.to_string())?;
        if let Some(variant) = &assignment.variant
            && (variant.is_empty() || variant.len() > 128 || variant.chars().any(char::is_control))
        {
            return Err("invalid experiment variant".into());
        }
        Ok(Self)
    }
}

impl PartialEq<(&str, &str, &str, &Subject)> for Assignment {
    fn eq(&self, (environment, generation, flag, subject): &(&str, &str, &str, &Subject)) -> bool {
        self.environment == *environment
            && self.generation == *generation
            && self.flag == *flag
            && self.subject == **subject
    }
}
