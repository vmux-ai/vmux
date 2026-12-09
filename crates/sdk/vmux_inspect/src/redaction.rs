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

pub struct RedactionPolicyMut<'a>(pub &'a mut RedactionRegistry);

impl RedactionPolicyMut<'_> {
    pub fn deny_type<T: 'static>(&mut self) {
        self.0.denied_types.insert(TypeId::of::<T>());
    }
}

#[derive(Clone, Copy)]
pub struct RedactionPolicy<'a>(pub &'a RedactionRegistry);

impl RedactionPolicy<'_> {
    pub fn is_type_redacted(self, type_id: Option<TypeId>, type_name: &str) -> bool {
        if let Some(id) = type_id
            && self.0.denied_types.contains(&id)
        {
            return true;
        }
        let lower = type_name.to_ascii_lowercase();
        for pattern in &self.0.type_patterns {
            if lower.contains(pattern) {
                return true;
            }
        }
        false
    }

    pub fn is_field_redacted(self, field_name: &str) -> bool {
        let lower = field_name.to_ascii_lowercase();
        if self.0.safe_fields.contains(&lower) {
            return false;
        }
        for pattern in &self.0.field_patterns {
            if lower.contains(pattern) {
                return true;
            }
        }
        false
    }

    pub fn redacted_type_placeholder(type_name: &str) -> String {
        format!("[REDACTED: {type_name}]")
    }

    pub fn redacted_field_placeholder() -> String {
        "[REDACTED]".to_string()
    }

    pub fn truncate_string(self, value: &str) -> String {
        if value.len() <= self.0.max_string_bytes {
            return value.to_string();
        }
        let end = value.floor_char_boundary(self.0.max_string_bytes);
        format!(
            "{}… ({} bytes truncated)",
            value.get(..end).unwrap_or_default(),
            value.len() - end
        )
    }

    pub fn max_collection_items(self) -> usize {
        self.0.max_collection_items
    }

    pub fn max_depth(self) -> usize {
        self.0.max_depth
    }
}
