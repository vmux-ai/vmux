pub(super) struct CommandPreview<'a>(pub(super) &'a str);

impl From<CommandPreview<'_>> for Option<String> {
    fn from(input: CommandPreview<'_>) -> Self {
        let command = input.0.lines().next()?.trim();
        if command.is_empty() {
            return None;
        }
        let mut preview = String::new();
        for token in command.split_whitespace() {
            let (rendered, redact_rest) = <(String, bool)>::from(PreviewToken(token));
            if !preview.is_empty() {
                preview.push(' ');
            }
            preview.push_str(&rendered);
            if redact_rest {
                preview.push_str(" •••");
                break;
            }
            if preview.chars().count() > 160 {
                preview = preview.chars().take(159).collect();
                preview.push('…');
                break;
            }
        }
        Some(preview)
    }
}

struct PreviewUrl<'a>(&'a str);

impl From<PreviewUrl<'_>> for Option<String> {
    fn from(input: PreviewUrl<'_>) -> Self {
        let value = input.0;
        let quote = value
            .chars()
            .next()
            .filter(|character| matches!(character, '\'' | '"'));
        let unquoted = quote.map_or(value, |quote| value.trim_matches(quote));
        let lower = unquoted.to_ascii_lowercase();
        let scheme_end = lower
            .strip_prefix("http://")
            .map(|_| "http://".len())
            .or_else(|| lower.strip_prefix("https://").map(|_| "https://".len()))?;
        let (scheme, after_scheme) = unquoted.split_at_checked(scheme_end)?;
        let authority_len = after_scheme
            .find(['/', '?', '#'])
            .unwrap_or(after_scheme.len());
        let (authority, tail) = after_scheme.split_at_checked(authority_len)?;
        let mut rendered = if let Some((_, host)) = authority.rsplit_once('@') {
            format!("{scheme}•••@{host}{tail}")
        } else {
            unquoted.to_string()
        };
        if let Some(delim) = rendered.find(['?', '#']) {
            rendered.truncate(delim + 1);
            rendered.push('…');
        }
        if let Some(quote) = quote {
            rendered.insert(0, quote);
            rendered.push(quote);
        }
        Some(rendered)
    }
}

struct PreviewToken<'a>(&'a str);

impl From<PreviewToken<'_>> for (String, bool) {
    fn from(input: PreviewToken<'_>) -> Self {
        let redacts_value = |value: &str| {
            matches!(
                value.to_ascii_lowercase().as_str(),
                "--user"
                    | "--proxy-user"
                    | "--header"
                    | "--cookie"
                    | "--cookie-jar"
                    | "--cert"
                    | "--key"
            )
        };
        let sensitive = |value: &str| {
            let value = value
                .trim_matches(|ch: char| !ch.is_ascii_alphanumeric() && ch != '_')
                .to_ascii_lowercase();
            "token|password|passwd|secret|credential|authorization|cookie|api_key|apikey|api-key|auth-token|access-token|access_key|private_key|signature"
                .split('|')
                .any(|needle| value.contains(needle))
        };
        let token = input.0;
        if matches!(token, "-H" | "-b" | "-U" | "-u") || redacts_value(token) {
            return (token.to_string(), true);
        }
        if token.len() > 2
            && let Some(prefix @ ("-u" | "-U")) = token.get(..2)
        {
            return (format!("{prefix}•••"), false);
        }
        if token.len() > 2
            && let Some(prefix @ ("-H" | "-b")) = token.get(..2)
        {
            return (prefix.to_string(), true);
        }
        if let Some(url) = Option::<String>::from(PreviewUrl(token)) {
            return (url, false);
        }
        if let Some((name, value)) = token.split_once('=') {
            if sensitive(name) || redacts_value(name) {
                return (format!("{name}=•••"), false);
            }
            if let Some(redacted) = Option::<String>::from(PreviewUrl(value)) {
                return (format!("{name}={redacted}"), false);
            }
        }
        if sensitive(token) || matches!(token.to_ascii_lowercase().as_str(), "bearer" | "basic") {
            return (token.to_string(), true);
        }
        let unquoted = token.trim_matches(['\'', '"']);
        let opaque = unquoted.len() >= 32
            && !unquoted.contains('/')
            && unquoted.chars().all(|ch| {
                ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '.' | '+' | '=' | '/')
            });
        if opaque {
            return ("•••".to_string(), false);
        }
        (token.to_string(), false)
    }
}
