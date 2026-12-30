#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChromeWebStore(pub String);

impl TryFrom<&str> for ChromeWebStore {
    type Error = ();

    fn try_from(input: &str) -> Result<Self, Self::Error> {
        let is_extension_id = |value: &str| {
            value.len() == 32 && value.bytes().all(|byte| (b'a'..=b'p').contains(&byte))
        };
        let trimmed = input.trim();
        if is_extension_id(trimmed) {
            return Ok(Self(trimmed.to_string()));
        }
        trimmed
            .split(['/', '?', '#'])
            .find(|segment| is_extension_id(segment))
            .map(|id| Self(id.to_string()))
            .ok_or(())
    }
}

pub type CrxUrlFn<'a> = Box<dyn FnOnce(&str) -> String + 'a>;

impl<'a> From<&'a ChromeWebStore> for CrxUrlFn<'a> {
    fn from(store: &'a ChromeWebStore) -> Self {
        Box::new(move |prodversion| {
            format!(
                "https://clients2.google.com/service/update2/crx?response=redirect&acceptformat=crx2,crx3&prodversion={prodversion}&x=id%3D{}%26installsource%3Dondemand%26uc",
                store.0
            )
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_id_from_new_store_url() {
        let store = ChromeWebStore::try_from(
            "https://chromewebstore.google.com/detail/ublock-origin/cjpalhdlnbpafiamejdnhcphjbkeiagm",
        )
        .unwrap();
        assert_eq!(store.0, "cjpalhdlnbpafiamejdnhcphjbkeiagm");
    }

    #[test]
    fn extracts_id_from_legacy_url() {
        let store = ChromeWebStore::try_from(
            "https://chrome.google.com/webstore/detail/foo/aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
        )
        .unwrap();
        assert_eq!(store.0, "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa");
    }

    #[test]
    fn accepts_bare_id() {
        let store = ChromeWebStore::try_from("bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb").unwrap();
        assert_eq!(store.0, "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb");
    }

    #[test]
    fn rejects_junk() {
        assert!(ChromeWebStore::try_from("not an extension").is_err());
        assert!(ChromeWebStore::try_from("https://example.com").is_err());
    }

    #[test]
    fn rejects_wrong_length_or_chars() {
        assert!(ChromeWebStore::try_from("zzzz").is_err());
        assert!(ChromeWebStore::try_from("qqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqq").is_err());
    }

    #[test]
    fn builds_crx_url() {
        let store = ChromeWebStore("cjpalhdlnbpafiamejdnhcphjbkeiagm".into());
        let url = CrxUrlFn::from(&store)("120.0.0.0");
        assert!(url.contains("id%3Dcjpalhdlnbpafiamejdnhcphjbkeiagm"));
        assert!(url.contains("prodversion=120.0.0.0"));
        assert!(url.contains("acceptformat=crx2,crx3"));
    }
}
