#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitDiffPath(pub String);

impl From<(&str, &str)> for GitDiffPath {
    fn from((prefix, display): (&str, &str)) -> Self {
        let full = format!("{prefix}{display}");
        let needs_quote = full
            .bytes()
            .any(|b| matches!(b, b'"' | b'\\' | b'\n' | b'\r' | b'\t') || b < 0x20 || b == 0x7f);
        if !needs_quote {
            return Self(full);
        }
        let mut out = String::with_capacity(full.len() + 2);
        out.push('"');
        for ch in full.chars() {
            match ch {
                '\\' => out.push_str("\\\\"),
                '"' => out.push_str("\\\""),
                '\n' => out.push_str("\\n"),
                '\r' => out.push_str("\\r"),
                '\t' => out.push_str("\\t"),
                c if (c as u32) < 0x20 || c == '\x7f' => {
                    out.push_str(&format!("\\{:03o}", c as u32));
                }
                c => out.push(c),
            }
        }
        out.push('"');
        Self(out)
    }
}

impl TryFrom<&str> for GitDiffPath {
    type Error = ();

    fn try_from(raw: &str) -> Result<Self, Self::Error> {
        let rest = raw.strip_prefix("diff --git ").ok_or(())?;
        let bytes = rest.as_bytes();
        let parse_c_quoted = |start: usize| -> Option<(String, usize)> {
            if bytes.get(start) != Some(&b'"') {
                return None;
            }
            let mut pos = start + 1;
            let mut out = Vec::new();
            while pos < bytes.len() && bytes[pos] != b'"' {
                if bytes[pos] == b'\\' && pos + 1 < bytes.len() {
                    pos += 1;
                    match bytes[pos] {
                        b'n' => out.push(b'\n'),
                        b'r' => out.push(b'\r'),
                        b't' => out.push(b'\t'),
                        b'\\' => out.push(b'\\'),
                        b'"' => out.push(b'"'),
                        d @ b'0'..=b'7' => {
                            let mut val = u32::from(d - b'0');
                            for _ in 0..2 {
                                if pos + 1 < bytes.len() && matches!(bytes[pos + 1], b'0'..=b'7') {
                                    pos += 1;
                                    val = (val << 3) | u32::from(bytes[pos] - b'0');
                                }
                            }
                            out.push(val as u8);
                        }
                        other => out.push(other),
                    }
                } else {
                    out.push(bytes[pos]);
                }
                pos += 1;
            }
            if pos < bytes.len() && bytes[pos] == b'"' {
                pos += 1;
            }
            Some((String::from_utf8_lossy(&out).into_owned(), pos))
        };
        if rest.starts_with('"') {
            let (_, mut pos) = parse_c_quoted(0).ok_or(())?;
            if bytes.get(pos) != Some(&b' ') {
                return Err(());
            }
            pos += 1;
            let second = if bytes.get(pos) == Some(&b'"') {
                parse_c_quoted(pos).ok_or(())?.0
            } else {
                rest.get(pos..).ok_or(())?.to_string()
            };
            let path = second.strip_prefix("b/").unwrap_or(&second);
            return Ok(Self(path.to_string()));
        }
        if rest.ends_with('"') {
            if bytes.len() < 2 || *bytes.last().ok_or(())? != b'"' {
                return Err(());
            }
            let mut start = None;
            let mut i = bytes.len() - 1;
            while i > 0 {
                i -= 1;
                if bytes[i] == b'"' {
                    let mut backslashes = 0usize;
                    let mut k = i;
                    while k > 0 && bytes[k - 1] == b'\\' {
                        backslashes += 1;
                        k -= 1;
                    }
                    if backslashes.is_multiple_of(2) {
                        start = Some(i);
                        break;
                    }
                }
            }
            let (second, _) = parse_c_quoted(start.ok_or(())?).ok_or(())?;
            let path = second.strip_prefix("b/").unwrap_or(&second);
            return Ok(Self(path.to_string()));
        }
        if rest.len() > 1 && (rest.len() - 1).is_multiple_of(2) {
            let mid = (rest.len() - 1) / 2;
            if let Some((left, right)) = rest.split_at_checked(mid)
                && let Some(right) = right.strip_prefix(' ')
                && let Some(a_path) = left.strip_prefix("a/")
                && let Some(b_path) = right.strip_prefix("b/")
                && a_path == b_path
            {
                return Ok(Self(b_path.to_string()));
            }
        }
        let (_, b_path) = rest.rsplit_once(" b/").ok_or(())?;
        Ok(Self(b_path.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn handles_spaces_and_c_quoting_round_trip() {
        let trailing =
            GitDiffPath::try_from(r#"diff --git a/my dir/old.txt "b/my dir/new\tfile.txt""#)
                .expect("trailing quoted path");
        assert_eq!(trailing.0, "my dir/new\tfile.txt");

        let leading = GitDiffPath::try_from(r#"diff --git "a/old\tfile.txt" b/my dir/new.txt"#)
            .expect("leading quoted path");
        assert_eq!(leading.0, "my dir/new.txt");

        let left = GitDiffPath::from(("a/", "dir/has \"quote\"\nline.txt")).0;
        let right = GitDiffPath::from(("b/", "dir/has \"quote\"\nline.txt")).0;
        let round_trip = GitDiffPath::try_from(format!("diff --git {left} {right}").as_str())
            .expect("round-trip header path");
        assert_eq!(round_trip.0, "dir/has \"quote\"\nline.txt");
    }
}
