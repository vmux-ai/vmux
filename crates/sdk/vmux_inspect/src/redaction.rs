use std::any::TypeId;
use std::collections::HashSet;

use bevy_ecs::prelude::Resource;

const SENSITIVE_TYPE_PATTERNS: &[&str] = &[
    "credential",
    "secret",
    "token",
    "password",
    "passphrase",
    "privatekey",
    "private_key",
    "apikey",
    "api_key",
    "bearer",
    "cookie",
    "oauth",
    "vaultsecret",
    "mcpauthspec",
    "accountrelaycredential",
];

const SENSITIVE_FIELD_PATTERNS: &[&str] = &[
    "token",
    "secret",
    "password",
    "passphrase",
    "credential",
    "api_key",
    "apikey",
    "private_key",
    "privatekey",
    "cookie",
    "authorization",
    "session_key",
    "access_key",
    "refresh_key",
    "bearer",
];

const SAFE_FIELD_ALLOWLIST: &[&str] = &[
    "token_count",
    "tokens",
    "max_tokens",
    "prompt_tokens",
    "completion_tokens",
    "has_credential",
    "has_token",
    "secret_count",
    "credential_state",
    "auth_mode",
    "oauth_supported",
];

#[derive(Resource, Clone, Debug)]
pub struct RedactionRegistry {
    pub denied_types: HashSet<TypeId>,
    pub type_patterns: Vec<String>,
    pub field_patterns: Vec<String>,
    pub safe_fields: HashSet<String>,
    pub max_string_bytes: usize,
    pub max_collection_items: usize,
    pub max_depth: usize,
}

impl Default for RedactionRegistry {
    fn default() -> Self {
        Self {
            denied_types: HashSet::new(),
            type_patterns: SENSITIVE_TYPE_PATTERNS
                .iter()
                .map(|value| (*value).to_string())
                .collect(),
            field_patterns: SENSITIVE_FIELD_PATTERNS
                .iter()
                .map(|value| (*value).to_string())
                .collect(),
            safe_fields: SAFE_FIELD_ALLOWLIST
                .iter()
                .map(|value| (*value).to_string())
                .collect(),
            max_string_bytes: 4096,
            max_collection_items: 128,
            max_depth: 8,
        }
    }
}

pub(crate) const REDACTED_FIELD_PLACEHOLDER: &str = "[REDACTED]";

pub(crate) struct RedactedTypePlaceholder(pub(crate) String);

impl From<&str> for RedactedTypePlaceholder {
    fn from(type_name: &str) -> Self {
        Self(format!("[REDACTED: {type_name}]"))
    }
}

#[derive(Clone, Copy)]
pub(crate) struct RedactedType<'a> {
    pub(crate) registry: &'a RedactionRegistry,
    pub(crate) type_id: Option<TypeId>,
    pub(crate) type_name: &'a str,
}

impl From<RedactedType<'_>> for bool {
    fn from(check: RedactedType<'_>) -> Self {
        if let Some(id) = check.type_id
            && check.registry.denied_types.contains(&id)
        {
            return true;
        }
        let lower = check.type_name.to_ascii_lowercase();
        for pattern in &check.registry.type_patterns {
            if lower.contains(pattern) {
                return true;
            }
        }
        false
    }
}

#[derive(Clone, Copy)]
pub(crate) struct RedactedField<'a> {
    pub(crate) registry: &'a RedactionRegistry,
    pub(crate) field_name: &'a str,
}

impl From<RedactedField<'_>> for bool {
    fn from(check: RedactedField<'_>) -> Self {
        let lower = check.field_name.to_ascii_lowercase();
        if check.registry.safe_fields.contains(&lower) {
            return false;
        }
        for pattern in &check.registry.field_patterns {
            if lower.contains(pattern) {
                return true;
            }
        }
        false
    }
}

#[derive(Clone, Copy)]
pub(crate) struct TruncatedText<'a> {
    pub(crate) registry: &'a RedactionRegistry,
    pub(crate) value: &'a str,
}

impl From<TruncatedText<'_>> for String {
    fn from(input: TruncatedText<'_>) -> Self {
        if input.value.len() <= input.registry.max_string_bytes {
            return input.value.to_string();
        }
        let end = input
            .value
            .floor_char_boundary(input.registry.max_string_bytes);
        format!(
            "{}… ({} bytes truncated)",
            input.value.get(..end).unwrap_or_default(),
            input.value.len() - end
        )
    }
}
