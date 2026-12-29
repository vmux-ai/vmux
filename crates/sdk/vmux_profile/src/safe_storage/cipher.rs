use ring::rand::{SecureRandom, SystemRandom};
use ring::{aead, hkdf};
use zeroize::Zeroizing;

use super::{
    BROWSER_KEY_LENGTH, BrowserKey, DATA_KEY_LENGTH, DataKey, RootKey, SafeStorageError,
    VaultWrappingKey,
};

const NONCE_LENGTH: usize = 12;
const ENVELOPE_HEADER: &[u8] = b"vmux-safe-storage-envelope-v1\0";
const HKDF_SALT: &[u8] = b"vmux-safe-storage-hkdf-v1";
const BROWSER_CONTEXT: &[u8] = b"vmux-safe-storage-browser-v1";
const MCP_CONTEXT: &[u8] = b"vmux-safe-storage-mcp-v1";
const ACCOUNT_CONTEXT: &[u8] = b"vmux-safe-storage-account-v1";
const VAULT_CONTEXT: &[u8] = b"vmux-safe-storage-vault-wrap-v1";

pub(super) struct SafeStorageCipher {
    root: RootKey,
}

impl From<RootKey> for SafeStorageCipher {
    fn from(root: RootKey) -> Self {
        Self { root }
    }
}

struct DerivedKeyLength(usize);

impl hkdf::KeyType for DerivedKeyLength {
    fn len(&self) -> usize {
        self.0
    }
}

struct DerivedBytes<const N: usize>([u8; N]);

impl<const N: usize> TryFrom<(&RootKey, &[u8], &[u8])> for DerivedBytes<N> {
    type Error = SafeStorageError;

    fn try_from((root, label, context): (&RootKey, &[u8], &[u8])) -> Result<Self, Self::Error> {
        let mut output = [0_u8; N];
        let prk = hkdf::Salt::new(hkdf::HKDF_SHA256, HKDF_SALT).extract(root.as_bytes());
        let info = [label, context];
        let output_key = prk
            .expand(&info, DerivedKeyLength(output.len()))
            .map_err(|_| SafeStorageError::Crypto("failed to derive Vmux Safe Storage key"))?;
        output_key
            .fill(&mut output)
            .map_err(|_| SafeStorageError::Crypto("failed to derive Vmux Safe Storage key"))?;
        Ok(Self(output))
    }
}

struct SealedBytes(Vec<u8>);

impl TryFrom<(&[u8; DATA_KEY_LENGTH], &[u8], &[u8])> for SealedBytes {
    type Error = SafeStorageError;

    fn try_from(
        (key, aad, plaintext): (&[u8; DATA_KEY_LENGTH], &[u8], &[u8]),
    ) -> Result<Self, Self::Error> {
        let key = aead::UnboundKey::new(&aead::AES_256_GCM, key).map_err(|_| {
            SafeStorageError::Crypto("failed to initialize Vmux Safe Storage encryption")
        })?;
        let key = aead::LessSafeKey::new(key);
        let mut nonce = [0_u8; NONCE_LENGTH];
        SystemRandom::new()
            .fill(&mut nonce)
            .map_err(|_| SafeStorageError::Crypto("failed to generate Vmux Safe Storage nonce"))?;
        let mut encrypted = plaintext.to_vec();
        key.seal_in_place_append_tag(
            aead::Nonce::assume_unique_for_key(nonce),
            aead::Aad::from(aad),
            &mut encrypted,
        )
        .map_err(|_| SafeStorageError::Crypto("failed to encrypt Vmux Safe Storage data"))?;
        let mut envelope =
            Vec::with_capacity(ENVELOPE_HEADER.len() + nonce.len() + encrypted.len());
        envelope.extend_from_slice(ENVELOPE_HEADER);
        envelope.extend_from_slice(&nonce);
        envelope.extend_from_slice(&encrypted);
        Ok(Self(envelope))
    }
}

struct OpenedBytes(Zeroizing<Vec<u8>>);

impl TryFrom<(&[u8; DATA_KEY_LENGTH], &[u8], &[u8])> for OpenedBytes {
    type Error = SafeStorageError;

    fn try_from(
        (key, aad, envelope): (&[u8; DATA_KEY_LENGTH], &[u8], &[u8]),
    ) -> Result<Self, Self::Error> {
        let Some(envelope) = envelope.strip_prefix(ENVELOPE_HEADER) else {
            return Err(SafeStorageError::UnsupportedVersion);
        };
        if envelope.len() < NONCE_LENGTH + aead::AES_256_GCM.tag_len() {
            return Err(SafeStorageError::CorruptEnvelope);
        }
        let (nonce, ciphertext) = envelope.split_at(NONCE_LENGTH);
        let nonce: [u8; NONCE_LENGTH] = nonce
            .try_into()
            .map_err(|_| SafeStorageError::CorruptEnvelope)?;
        let key = aead::UnboundKey::new(&aead::AES_256_GCM, key).map_err(|_| {
            SafeStorageError::Crypto("failed to initialize Vmux Safe Storage decryption")
        })?;
        let key = aead::LessSafeKey::new(key);
        let mut plaintext = Zeroizing::new(ciphertext.to_vec());
        let length = key
            .open_in_place(
                aead::Nonce::assume_unique_for_key(nonce),
                aead::Aad::from(aad),
                &mut plaintext,
            )
            .map_err(|_| SafeStorageError::CorruptEnvelope)?
            .len();
        plaintext.truncate(length);
        Ok(Self(plaintext))
    }
}

impl TryFrom<&SafeStorageCipher> for BrowserKey {
    type Error = SafeStorageError;

    fn try_from(cipher: &SafeStorageCipher) -> Result<Self, Self::Error> {
        let derived =
            DerivedBytes::<BROWSER_KEY_LENGTH>::try_from((&cipher.root, BROWSER_CONTEXT, &[][..]))?;
        Ok(Self::new(derived.0))
    }
}

impl TryFrom<(&SafeStorageCipher, &[u8], &[u8])> for DataKey {
    type Error = SafeStorageError;

    fn try_from(
        (cipher, label, context): (&SafeStorageCipher, &[u8], &[u8]),
    ) -> Result<Self, Self::Error> {
        let derived = DerivedBytes::<DATA_KEY_LENGTH>::try_from((&cipher.root, label, context))?;
        Ok(Self::new(derived.0))
    }
}

impl TryFrom<(&SafeStorageCipher, &str)> for VaultWrappingKey {
    type Error = SafeStorageError;

    fn try_from((cipher, vault_id): (&SafeStorageCipher, &str)) -> Result<Self, Self::Error> {
        let derived = DerivedBytes::<DATA_KEY_LENGTH>::try_from((
            &cipher.root,
            VAULT_CONTEXT,
            vault_id.as_bytes(),
        ))?;
        Ok(Self::new(derived.0))
    }
}

pub(super) struct SealedMcp(pub(super) Vec<u8>);

impl TryFrom<(&SafeStorageCipher, &str, &[u8])> for SealedMcp {
    type Error = SafeStorageError;

    fn try_from(
        (cipher, account, plaintext): (&SafeStorageCipher, &str, &[u8]),
    ) -> Result<Self, Self::Error> {
        let key = DataKey::try_from((cipher, MCP_CONTEXT, &[][..]))?;
        SealedBytes::try_from((key.as_bytes(), account.as_bytes(), plaintext))
            .map(|sealed| Self(sealed.0))
    }
}

pub(super) struct OpenedMcp(pub(super) Zeroizing<Vec<u8>>);

impl TryFrom<(&SafeStorageCipher, &str, &[u8])> for OpenedMcp {
    type Error = SafeStorageError;

    fn try_from(
        (cipher, account, envelope): (&SafeStorageCipher, &str, &[u8]),
    ) -> Result<Self, Self::Error> {
        let key = DataKey::try_from((cipher, MCP_CONTEXT, &[][..]))?;
        OpenedBytes::try_from((key.as_bytes(), account.as_bytes(), envelope))
            .map(|opened| Self(opened.0))
    }
}

pub(super) struct SealedAccount(pub(super) Vec<u8>);

impl TryFrom<(&SafeStorageCipher, &str, &[u8])> for SealedAccount {
    type Error = SafeStorageError;

    fn try_from(
        (cipher, scope, plaintext): (&SafeStorageCipher, &str, &[u8]),
    ) -> Result<Self, Self::Error> {
        let key = DataKey::try_from((cipher, ACCOUNT_CONTEXT, &[][..]))?;
        SealedBytes::try_from((key.as_bytes(), scope.as_bytes(), plaintext))
            .map(|sealed| Self(sealed.0))
    }
}

pub(super) struct OpenedAccount(pub(super) Zeroizing<Vec<u8>>);

impl TryFrom<(&SafeStorageCipher, &str, &[u8])> for OpenedAccount {
    type Error = SafeStorageError;

    fn try_from(
        (cipher, scope, envelope): (&SafeStorageCipher, &str, &[u8]),
    ) -> Result<Self, Self::Error> {
        let key = DataKey::try_from((cipher, ACCOUNT_CONTEXT, &[][..]))?;
        OpenedBytes::try_from((key.as_bytes(), scope.as_bytes(), envelope))
            .map(|opened| Self(opened.0))
    }
}

pub(super) struct WrappedVaultKey(pub(super) Vec<u8>);

impl TryFrom<(&SafeStorageCipher, &str, &[u8])> for WrappedVaultKey {
    type Error = SafeStorageError;

    fn try_from(
        (cipher, vault_id, plaintext): (&SafeStorageCipher, &str, &[u8]),
    ) -> Result<Self, Self::Error> {
        let key = VaultWrappingKey::try_from((cipher, vault_id))?;
        SealedBytes::try_from((key.as_bytes(), vault_id.as_bytes(), plaintext))
            .map(|sealed| Self(sealed.0))
    }
}

pub(super) struct UnwrappedVaultKey(pub(super) Zeroizing<Vec<u8>>);

impl TryFrom<(&SafeStorageCipher, &str, &[u8])> for UnwrappedVaultKey {
    type Error = SafeStorageError;

    fn try_from(
        (cipher, vault_id, envelope): (&SafeStorageCipher, &str, &[u8]),
    ) -> Result<Self, Self::Error> {
        let key = VaultWrappingKey::try_from((cipher, vault_id))?;
        OpenedBytes::try_from((key.as_bytes(), vault_id.as_bytes(), envelope))
            .map(|opened| Self(opened.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::safe_storage::ROOT_KEY_LENGTH;

    impl SafeStorageCipher {
        fn test_fixture() -> Self {
            let mut root = [0_u8; ROOT_KEY_LENGTH];
            for (index, byte) in root.iter_mut().enumerate() {
                *byte = index as u8;
            }
            Self::from(RootKey::new(root))
        }
    }

    #[test]
    fn derived_keys_are_domain_separated() {
        let cipher = SafeStorageCipher::test_fixture();
        let browser = BrowserKey::try_from(&cipher).unwrap();
        let mcp = DataKey::try_from((&cipher, MCP_CONTEXT, &[][..])).unwrap();
        let first_vault = VaultWrappingKey::try_from((&cipher, "first")).unwrap();
        let second_vault = VaultWrappingKey::try_from((&cipher, "second")).unwrap();

        assert_ne!(browser.as_bytes().as_slice(), mcp.as_bytes().as_slice());
        assert_ne!(mcp.as_bytes(), first_vault.as_bytes());
        assert_ne!(first_vault.as_bytes(), second_vault.as_bytes());
    }

    #[test]
    fn encrypted_data_requires_the_matching_domain_and_context() {
        let cipher = SafeStorageCipher::test_fixture();
        let encrypted = SealedMcp::try_from((&cipher, "personal:linear", b"secret".as_slice()))
            .unwrap()
            .0;

        assert_eq!(
            OpenedMcp::try_from((&cipher, "personal:linear", encrypted.as_slice()))
                .unwrap()
                .0
                .as_slice(),
            b"secret"
        );
        assert!(OpenedMcp::try_from((&cipher, "personal:github", encrypted.as_slice())).is_err());
        assert!(
            UnwrappedVaultKey::try_from((&cipher, "personal:linear", encrypted.as_slice()))
                .is_err()
        );
        let device =
            SealedAccount::try_from((&cipher, "local/server", b"private device key".as_slice()))
                .unwrap()
                .0;
        assert_eq!(
            OpenedAccount::try_from((&cipher, "local/server", device.as_slice()))
                .unwrap()
                .0
                .as_slice(),
            b"private device key"
        );
        assert!(OpenedAccount::try_from((&cipher, "other/server", device.as_slice())).is_err());
        assert!(OpenedMcp::try_from((&cipher, "local/server", device.as_slice())).is_err());
        assert!(
            OpenedAccount::try_from((&cipher, "personal:linear", encrypted.as_slice())).is_err()
        );
    }

    #[test]
    fn encrypted_data_rejects_tampering() {
        let cipher = SafeStorageCipher::test_fixture();
        let mut encrypted = WrappedVaultKey::try_from((&cipher, "vault", b"secret".as_slice()))
            .unwrap()
            .0;
        *encrypted.last_mut().unwrap() ^= 1;

        assert!(UnwrappedVaultKey::try_from((&cipher, "vault", encrypted.as_slice())).is_err());
    }
}
