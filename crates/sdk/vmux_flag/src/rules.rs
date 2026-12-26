use std::collections::BTreeMap;

#[cfg(feature = "ecs")]
use bevy_ecs::prelude::*;
use serde::{Deserialize, Serialize};

use crate::model::FlagValue;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ecs", derive(Component))]
pub struct FlagCloudSnapshot {
    pub revision: u64,
    pub rules: BTreeMap<String, CloudFlagRule>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CloudFlagRule {
    pub default_value: Option<FlagValue>,
    pub default_variant: Option<String>,
    pub targeting: Vec<TargetingRule>,
    pub rollout: Option<RolloutRule>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TargetingRule {
    pub conditions: Vec<AttributeCondition>,
    pub value: FlagValue,
    pub variant: Option<String>,
    pub rollout: Option<RolloutRule>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AttributeCondition {
    pub attribute: String,
    pub operator: MatchOperator,
    pub values: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum MatchOperator {
    Equals,
    NotEquals,
    In,
    NotIn,
    Contains,
    StartsWith,
    EndsWith,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RolloutRule {
    pub percentage: u8,
    pub bucket_by: String,
    pub salt: String,
    pub value: FlagValue,
    pub variant: Option<String>,
}
