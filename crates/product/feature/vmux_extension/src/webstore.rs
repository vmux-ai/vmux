#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChromeWebStore(pub String);

impl TryFrom<&str> for ChromeWebStore {
    type Error = ();

    fn try_from(input: &str) -> Result<Self, Self::Error> {
        let trimmed = input.trim();
        if Self::is_extension_id(trimmed) {
            return Ok(Self(trimmed.to_string()));
        }
        trimmed
            .split(['/', '?', '#'])
            .find(|segment| Self::is_extension_id(segment))
            .map(|id| Self(id.to_string()))
            .ok_or(())
    }
}

impl ChromeWebStore {
    pub fn crx_url(&self, prodversion: &str) -> String {
        format!(
            "https://clients2.google.com/service/update2/crx?response=redirect&acceptformat=crx2,crx3&prodversion={prodversion}&x=id%3D{}%26installsource%3Dondemand%26uc",
            self.0
        )
    }

    fn is_extension_id(value: &str) -> bool {
        value.len() == 32 && value.bytes().all(|byte| (b'a'..=b'p').contains(&byte))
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
        let url = ChromeWebStore("cjpalhdlnbpafiamejdnhcphjbkeiagm".into()).crx_url("120.0.0.0");
        assert!(url.contains("id%3Dcjpalhdlnbpafiamejdnhcphjbkeiagm"));
        assert!(url.contains("prodversion=120.0.0.0"));
        assert!(url.contains("acceptformat=crx2,crx3"));
    }
}
