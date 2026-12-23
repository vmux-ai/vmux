use zeroize::Zeroize;

#[derive(
    Clone,
    PartialEq,
    Eq,
    serde::Serialize,
    serde::Deserialize,
    rkyv::Archive,
    rkyv::Serialize,
    rkyv::Deserialize,
)]
#[serde(transparent)]
pub(crate) struct ZeroizedString(pub(crate) String);

impl Drop for ZeroizedString {
    fn drop(&mut self) {
        self.0.zeroize();
    }
}

#[derive(
    Clone,
    PartialEq,
    Eq,
    serde::Serialize,
    serde::Deserialize,
    rkyv::Archive,
    rkyv::Serialize,
    rkyv::Deserialize,
)]
#[serde(transparent)]
pub struct Secret(ZeroizedString);

impl Secret {
    pub fn new(value: String) -> Self {
        Self(ZeroizedString(value))
    }

    pub fn expose(&self) -> &str {
        &self.0.0
    }
}

impl std::fmt::Debug for Secret {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("[REDACTED]")
    }
}
