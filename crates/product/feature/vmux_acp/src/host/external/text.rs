use std::io::{BufRead, Read};

use vmux_session::ProviderSession;

pub(crate) const PROVIDER_READ_LIMIT: usize = 256 * 1024 * 1024;
pub(crate) const PROVIDER_LINE_LIMIT: usize = 2 * 1024 * 1024;

pub(crate) trait Reader: Send + Sync {
    fn read(&self) -> Result<Vec<ProviderSession>, String>;
}

pub(crate) struct BoundedLines<R> {
    reader: R,
    remaining: usize,
    consumed: usize,
    line_start: usize,
}

impl<R: BufRead> BoundedLines<R> {
    pub(crate) fn new(reader: R) -> Self {
        Self {
            reader,
            remaining: PROVIDER_READ_LIMIT,
            consumed: 0,
            line_start: 0,
        }
    }

    pub(crate) fn consumed(&self) -> usize {
        self.consumed
    }

    pub(crate) fn line_start(&self) -> usize {
        self.line_start
    }
}

impl<R: BufRead> Iterator for BoundedLines<R> {
    type Item = String;

    fn next(&mut self) -> Option<Self::Item> {
        while self.remaining > 0 {
            self.line_start = self.consumed;
            let limit = self.remaining.min(PROVIDER_LINE_LIMIT.saturating_add(1));
            let mut bytes = Vec::new();
            let read = {
                let mut limited = Read::by_ref(&mut self.reader).take(limit as u64);
                limited.read_until(b'\n', &mut bytes).ok()?
            };
            if read == 0 {
                return None;
            }
            self.remaining = self.remaining.saturating_sub(read);
            self.consumed = self.consumed.saturating_add(read);
            if bytes.len() > PROVIDER_LINE_LIMIT {
                if bytes.last() != Some(&b'\n') {
                    let skipped = {
                        let mut limited =
                            Read::by_ref(&mut self.reader).take(self.remaining as u64);
                        limited.skip_until(b'\n').ok()?
                    };
                    self.remaining = self.remaining.saturating_sub(skipped);
                    self.consumed = self.consumed.saturating_add(skipped);
                }
                continue;
            }
            while matches!(bytes.last(), Some(b'\n' | b'\r')) {
                bytes.pop();
            }
            if let Ok(line) = String::from_utf8(bytes) {
                return Some(line);
            }
        }
        None
    }
}

pub(crate) struct Timestamp<'a>(pub(crate) &'a str);

impl Timestamp<'_> {
    pub(crate) fn parse(&self) -> i64 {
        chrono::DateTime::parse_from_rfc3339(self.0)
            .map(|timestamp| timestamp.timestamp_millis())
            .unwrap_or_default()
    }
}

pub(crate) struct PromptText<'a>(pub(crate) &'a str);

impl PromptText<'_> {
    pub(crate) fn compact(&self) -> String {
        let normalized = self.0.split_whitespace().collect::<Vec<_>>().join(" ");
        if normalized.chars().count() <= 160 {
            return normalized;
        }
        let mut compact = normalized.chars().take(159).collect::<String>();
        compact.push('…');
        compact
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn bounded_lines_caps_skip_until_at_remaining_budget() {
        let payload = vec![b'a'; PROVIDER_LINE_LIMIT + 64];
        let mut lines = BoundedLines {
            reader: Cursor::new(payload),
            remaining: PROVIDER_LINE_LIMIT + 10,
            consumed: 0,
            line_start: 0,
        };
        assert_eq!(lines.next(), None);
        assert_eq!(lines.consumed(), PROVIDER_LINE_LIMIT + 10);
        assert_eq!(lines.remaining, 0);
    }
}
