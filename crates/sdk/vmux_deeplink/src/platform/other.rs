use std::env;

use super::DeepLinkPlatform;
use crate::model::{DeepLinkReceived, DeepLinkSource};

pub(crate) struct Platform;

impl DeepLinkPlatform for Platform {
    fn extract_argv(args: &[String]) -> Vec<DeepLinkReceived> {
        let mut results = Vec::new();
        let mut literal = false;
        for arg in args.iter().skip(1) {
            if literal {
                if !arg.trim().is_empty() {
                    results.push(DeepLinkReceived {
                        raw: arg.clone(),
                        source: DeepLinkSource::CliArgv,
                    });
                }
                continue;
            }
            if arg == "--" {
                literal = true;
                continue;
            }
            if arg.starts_with('-') {
                continue;
            }
            if !arg.trim().is_empty() {
                results.push(DeepLinkReceived {
                    raw: arg.clone(),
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
