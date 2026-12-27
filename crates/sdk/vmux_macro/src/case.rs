use std::mem;

#[derive(Clone, Copy, PartialEq, Eq)]
enum WordMode {
    Boundary,
    Lowercase,
    Uppercase,
}

pub(crate) fn to_snake_case(input: &str) -> String {
    let mut out = String::new();
    for (index, word) in split_words(input).into_iter().enumerate() {
        if index > 0 {
            out.push('_');
        }
        for ch in word.chars() {
            for lower in ch.to_lowercase() {
                out.push(lower);
            }
        }
    }
    out
}

pub(crate) fn to_upper_camel_case(input: &str) -> String {
    let mut out = String::new();
    for word in split_words(input) {
        push_capitalized(&word, &mut out);
    }
    out
}

pub(crate) fn to_title_case(input: &str) -> String {
    let mut out = String::new();
    for (index, word) in split_words(input).into_iter().enumerate() {
        if index > 0 {
            out.push(' ');
        }
        push_capitalized(&word, &mut out);
    }
    out
}

fn push_capitalized(word: &str, out: &mut String) {
    let mut chars = word.chars();
    if let Some(first) = chars.next() {
        for upper in first.to_uppercase() {
            out.push(upper);
        }
        for ch in chars {
            for lower in ch.to_lowercase() {
                out.push(lower);
            }
        }
    }
}

fn split_words(input: &str) -> Vec<String> {
    let mut words = Vec::new();
    for segment in input.split(|ch: char| !ch.is_alphanumeric()) {
        let mut chars = segment.chars().peekable();
        let mut current = String::new();
        let mut mode = WordMode::Boundary;
        while let Some(ch) = chars.next() {
            if let Some(&next) = chars.peek() {
                let next_mode = if ch.is_lowercase() {
                    WordMode::Lowercase
                } else if ch.is_uppercase() {
                    WordMode::Uppercase
                } else {
                    mode
                };
                if next_mode == WordMode::Lowercase && next.is_uppercase() {
                    current.push(ch);
                    words.push(mem::take(&mut current));
                    mode = WordMode::Boundary;
                } else if mode == WordMode::Uppercase && ch.is_uppercase() && next.is_lowercase() {
                    words.push(mem::take(&mut current));
                    current.push(ch);
                    mode = WordMode::Boundary;
                } else {
                    current.push(ch);
                    mode = next_mode;
                }
            } else {
                current.push(ch);
                words.push(mem::take(&mut current));
            }
        }
    }
    words
}

#[cfg(test)]
mod tests {
    use super::{to_snake_case, to_title_case, to_upper_camel_case};

    #[test]
    fn converts_identifiers_to_snake_upper_camel_and_title_case() {
        assert_eq!(to_snake_case("OpenPageTool"), "open_page_tool");
        assert_eq!(to_snake_case("HTTPServer"), "http_server");
        assert_eq!(to_snake_case("XMLHttpRequest"), "xml_http_request");
        assert_eq!(to_snake_case("foo2Bar"), "foo2_bar");
        assert_eq!(to_snake_case("UTF8Decoder"), "utf8_decoder");
        assert_eq!(to_snake_case("open-new.tab/1"), "open_new_tab_1");
        assert_eq!(to_snake_case("___already__snake___"), "already_snake");
        assert_eq!(to_snake_case(""), "");

        assert_eq!(to_upper_camel_case("open_new_tab"), "OpenNewTab");
        assert_eq!(to_upper_camel_case("http_server"), "HttpServer");
        assert_eq!(to_upper_camel_case("foo-bar.baz"), "FooBarBaz");
        assert_eq!(to_upper_camel_case("2fa_code"), "2faCode");

        assert_eq!(to_title_case("NewWindow"), "New Window");
        assert_eq!(to_title_case("OpenDevTools"), "Open Dev Tools");
        assert_eq!(to_title_case("HTTPProxy"), "Http Proxy");
        assert_eq!(to_title_case("toggle_sidebar"), "Toggle Sidebar");
    }
}
