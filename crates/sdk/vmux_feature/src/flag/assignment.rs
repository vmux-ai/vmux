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

pub struct AssignmentOps<'a>(pub &'a Assignment);

impl AssignmentOps<'_> {
    pub fn validate(&self) -> Result<(), String> {
        for (value, limit) in [
            (&self.0.environment, 64),
            (&self.0.generation, 128),
            (&self.0.flag, 128),
        ] {
            if value.is_empty() || value.len() > limit || value.chars().any(char::is_control) {
                return Err("invalid experiment assignment identity".into());
            }
        }
        self.0.subject.validate()?;
        self.0.value.validate()?;
        if let Some(variant) = &self.0.variant
            && (variant.is_empty() || variant.len() > 128 || variant.chars().any(char::is_control))
        {
            return Err("invalid experiment variant".into());
        }
        Ok(())
    }

    pub fn matches(
        &self,
        environment: &str,
        generation: &str,
        flag: &str,
        subject: &Subject,
    ) -> bool {
        self.0.environment == environment
            && self.0.generation == generation
            && self.0.flag == flag
            && self.0.subject == *subject
    }
}
