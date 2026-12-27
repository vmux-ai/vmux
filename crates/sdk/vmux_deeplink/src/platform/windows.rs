use std::env;

use super::DeepLinkPlatform;
use crate::model::{DeepLinkReceived, DeepLinkSource};

pub(crate) struct Platform;

impl DeepLinkPlatform for Platform {
    fn extract_argv(args: &[String]) -> Vec<DeepLinkReceived> {
        let mut results = Vec::new();
        let mut literal = false;
        for arg in args.iter().skip(1) {
            let trimmed = arg.trim();
            if trimmed.is_empty() {
                continue;
            }
            if literal {
                results.push(DeepLinkReceived {
                    raw: trimmed.to_string(),
                    source: DeepLinkSource::CliArgv,
                });
                continue;
            }
            if trimmed == "--" {
                literal = true;
                continue;
            }
            if trimmed.starts_with('-')
                || (trimmed.starts_with('/') && !trimmed.contains(':') && !trimmed.contains('\\'))
            {
                continue;
            }
            let unquoted = trimmed
                .strip_prefix('"')
                .and_then(|value| value.strip_suffix('"'))
                .unwrap_or(trimmed);
            if !unquoted.is_empty() {
                results.push(DeepLinkReceived {
                    raw: unquoted.to_string(),
                    source: DeepLinkSource::CliArgv,
                });
            }
        }
        results
    }

    fn current_process_argv() -> Vec<DeepLinkReceived> {
        let args: Vec<String> = env::args().collect();
        Self::extract_argv(&args)
    }
}
