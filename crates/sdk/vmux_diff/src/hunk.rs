use std::fmt;

use crate::line::LineChange;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct HunkRange {
    pub old_start: u32,
    pub old_count: u32,
    pub new_start: u32,
    pub new_count: u32,
}

impl TryFrom<&str> for HunkRange {
    type Error = ();

    fn try_from(line: &str) -> Result<Self, Self::Error> {
        let body = line.strip_prefix("@@ ").ok_or(())?;
        let (ranges, _) = body.split_once(" @@").ok_or(())?;
        let mut parts = ranges.split_whitespace();
        let parse_span = |value: &str| -> Result<(u32, u32), ()> {
            let mut split = value.split(',');
            let start = split.next().ok_or(())?.parse().map_err(|_| ())?;
            let count = split
                .next()
                .map(|count| count.parse().unwrap_or(1))
                .unwrap_or(1);
            Ok((start, count))
        };
        let (old_start, old_count) =
            parse_span(parts.next().ok_or(())?.strip_prefix('-').ok_or(())?)?;
        let (new_start, new_count) =
            parse_span(parts.next().ok_or(())?.strip_prefix('+').ok_or(())?)?;
        Ok(Self {
            old_start,
            old_count,
            new_start,
            new_count,
        })
    }
}

impl fmt::Display for HunkRange {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "@@ -{},{} +{},{} @@",
            self.old_start, self.old_count, self.new_start, self.new_count
        )
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hunk {
    pub range: HunkRange,
    pub lines: Vec<LineChange>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_formats_hunk_headers() {
        let parsed = HunkRange::try_from("@@ -10,4 +12,6 @@ fn demo()").expect("valid hunk");
        assert_eq!(
            parsed,
            HunkRange {
                old_start: 10,
                old_count: 4,
                new_start: 12,
                new_count: 6,
            }
        );
        assert_eq!(parsed.to_string(), "@@ -10,4 +12,6 @@");

        let single = HunkRange::try_from("@@ -1 +1 @@").expect("implicit single-line count");
        assert_eq!(single.old_count, 1);
        assert_eq!(single.new_count, 1);
    }
}
