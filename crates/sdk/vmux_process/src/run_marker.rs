use std::str;

use vmux_api::service::RUN_OSC;
use vte::{Parser, Perform};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunMarker {
    pub token: String,
    pub exit: i32,
}

pub struct RunMarkerScanner {
    parser: Parser,
}

impl RunMarkerScanner {
    pub fn new() -> Self {
        Self {
            parser: Parser::new(),
        }
    }

    pub fn feed(&mut self, bytes: &[u8]) -> Vec<RunMarker> {
        let mut collector = Collector::default();
        self.parser.advance(&mut collector, bytes);
        collector.markers
    }
    #[cfg(test)]
    fn esc(seq: &str) -> Vec<u8> {
        seq.replace("\\e", "\u{1b}")
            .replace("\\a", "\u{07}")
            .into_bytes()
    }
}

impl Default for RunMarkerScanner {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Default)]
struct Collector {
    markers: Vec<RunMarker>,
}

impl Perform for Collector {
    fn osc_dispatch(&mut self, params: &[&[u8]], _bell_terminated: bool) {
        if params.first().copied() != Some(RUN_OSC.as_bytes()) {
            return;
        }
        let token = params
            .get(1)
            .and_then(|p| str::from_utf8(p).ok())
            .filter(|t| !t.is_empty());
        let exit = params
            .get(2)
            .and_then(|p| str::from_utf8(p).ok())
            .and_then(|s| s.trim().parse::<i32>().ok());
        if let (Some(token), Some(exit)) = (token, exit) {
            self.markers.push(RunMarker {
                token: token.to_string(),
                exit,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_token_and_exit() {
        let mut s = RunMarkerScanner::new();
        assert_eq!(
            s.feed(&RunMarkerScanner::esc("\\e]6973;abc123;0\\a")),
            vec![RunMarker {
                token: "abc123".to_string(),
                exit: 0
            }]
        );
    }

    #[test]
    fn extracts_nonzero_exit() {
        let mut s = RunMarkerScanner::new();
        assert_eq!(
            s.feed(&RunMarkerScanner::esc("\\e]6973;tok;130\\a")),
            vec![RunMarker {
                token: "tok".to_string(),
                exit: 130
            }]
        );
    }

    #[test]
    fn accepts_st_terminator() {
        let mut s = RunMarkerScanner::new();
        assert_eq!(
            s.feed(&RunMarkerScanner::esc("\\e]6973;tok;1\\e\\")),
            vec![RunMarker {
                token: "tok".to_string(),
                exit: 1
            }]
        );
    }

    #[test]
    fn reassembles_sequence_split_across_feeds() {
        let mut s = RunMarkerScanner::new();
        assert_eq!(s.feed(&RunMarkerScanner::esc("\\e]6973;tok")), vec![]);
        assert_eq!(
            s.feed(&RunMarkerScanner::esc(";7\\a")),
            vec![RunMarker {
                token: "tok".to_string(),
                exit: 7
            }]
        );
    }

    #[test]
    fn ignores_osc133_and_other_osc() {
        let mut s = RunMarkerScanner::new();
        assert_eq!(s.feed(&RunMarkerScanner::esc("\\e]133;D;0\\a")), vec![]);
        assert_eq!(
            s.feed(&RunMarkerScanner::esc("\\e]0;window title\\a")),
            vec![]
        );
    }

    #[test]
    fn ignores_plain_text() {
        let mut s = RunMarkerScanner::new();
        assert_eq!(s.feed(b"__VMUX_DONE_tok_0__\n"), vec![]);
    }

    #[test]
    fn drops_marker_with_missing_or_bad_exit() {
        let mut s = RunMarkerScanner::new();
        assert_eq!(s.feed(&RunMarkerScanner::esc("\\e]6973;tok\\a")), vec![]);
        assert_eq!(
            s.feed(&RunMarkerScanner::esc("\\e]6973;tok;notanumber\\a")),
            vec![]
        );
    }

    #[test]
    fn drops_marker_with_empty_token() {
        let mut s = RunMarkerScanner::new();
        assert_eq!(s.feed(&RunMarkerScanner::esc("\\e]6973;;0\\a")), vec![]);
    }
}
