use std::env;

use super::DeepLinkPlatform;
use crate::model::{DeepLinkReceived, DeepLinkSource};

pub(crate) struct Platform;

impl DeepLinkPlatform for Platform {
    fn extract_argv(args: &[String]) -> Vec<DeepLinkReceived> {
        let mut results = Vec::new();
        let mut literal = false;
        let mut skip_next = false;
        for arg in args.iter().skip(1) {
            if skip_next {
                skip_next = false;
                continue;
            }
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
            if arg.starts_with("-psn_") {
                continue;
            }
            if arg == "-NSDocumentRevisionsDebugMode" {
                skip_next = true;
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
