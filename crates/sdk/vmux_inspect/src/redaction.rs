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

pub(crate) fn is_type_redacted(
    redaction: &RedactionRegistry,
    type_id: Option<TypeId>,
    type_name: &str,
) -> bool {
    if let Some(id) = type_id
        && redaction.denied_types.contains(&id)
    {
        return true;
    }
    let lower = type_name.to_ascii_lowercase();
    for pattern in &redaction.type_patterns {
        if lower.contains(pattern) {
            return true;
        }
    }
    false
}

pub(crate) fn is_field_redacted(redaction: &RedactionRegistry, field_name: &str) -> bool {
    let lower = field_name.to_ascii_lowercase();
    if redaction.safe_fields.contains(&lower) {
        return false;
    }
    for pattern in &redaction.field_patterns {
        if lower.contains(pattern) {
            return true;
        }
    }
    false
}

pub(crate) fn redacted_type_placeholder(type_name: &str) -> String {
    format!("[REDACTED: {type_name}]")
}

pub(crate) fn redacted_field_placeholder() -> String {
    "[REDACTED]".to_string()
}

pub(crate) fn truncate_string(redaction: &RedactionRegistry, value: &str) -> String {
    if value.len() <= redaction.max_string_bytes {
        return value.to_string();
    }
    let mut end = redaction.max_string_bytes;
    while end > 0 && !value.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}… ({} bytes truncated)", &value[..end], value.len() - end)
}
