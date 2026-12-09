use std::collections::BTreeSet;

use sha2::{Digest, Sha256};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct R2Credentials {
    pub account_id: String,
    pub bucket: String,
    pub access_key_id: String,
    pub secret_access_key: String,
    pub media_base_url: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SignedPut {
    pub url: String,
    pub headers: Vec<(String, String)>,
}

pub(crate) struct SigV4Signer<'a>(pub &'a R2Credentials);

impl SigV4Signer<'_> {
    pub(crate) const CACHE_CONTROL: &'static str = "public, max-age=31536000, immutable";

    pub(crate) fn sign_put(
        &self,
        key: &str,
        content_type: &str,
        payload_sha256: &str,
        amz_date: &str,
    ) -> SignedPut {
        let clean_key = key.trim_start_matches('/');
        let date_stamp = amz_date
            .get(..amz_date.floor_char_boundary(amz_date.len().min(8)))
            .unwrap_or_default();
        let host = format!("{}.r2.cloudflarestorage.com", self.0.account_id);
        let canonical_uri = format!("/{}/{}", self.0.bucket, clean_key);
        let canonical_headers = format!(
            "cache-control:{}\ncontent-type:{content_type}\nhost:{host}\nx-amz-content-sha256:{payload_sha256}\nx-amz-date:{amz_date}\n",
            Self::CACHE_CONTROL
        );
        let signed_headers = "cache-control;content-type;host;x-amz-content-sha256;x-amz-date";
        let canonical_request = format!(
            "PUT\n{canonical_uri}\n\n{canonical_headers}\n{signed_headers}\n{payload_sha256}"
        );
        let scope = format!("{date_stamp}/auto/s3/aws4_request");
        let string_to_sign = format!(
            "AWS4-HMAC-SHA256\n{amz_date}\n{scope}\n{}",
            Self::sha256_hex(canonical_request.as_bytes())
        );
        let k_date = Self::hmac_sha256(
            format!("AWS4{}", self.0.secret_access_key).as_bytes(),
            date_stamp.as_bytes(),
        );
        let k_region = Self::hmac_sha256(&k_date, b"auto");
        let k_service = Self::hmac_sha256(&k_region, b"s3");
        let k_signing = Self::hmac_sha256(&k_service, b"aws4_request");
        let sig = Self::hex(&Self::hmac_sha256(&k_signing, string_to_sign.as_bytes()));
        let auth = format!(
            "AWS4-HMAC-SHA256 Credential={}/{scope}, SignedHeaders={signed_headers}, Signature={sig}",
            self.0.access_key_id
        );
        SignedPut {
            url: format!("https://{host}{canonical_uri}"),
            headers: vec![
                ("Authorization".into(), auth),
                ("Cache-Control".into(), Self::CACHE_CONTROL.into()),
                ("Content-Type".into(), content_type.into()),
                ("x-amz-content-sha256".into(), payload_sha256.into()),
                ("x-amz-date".into(), amz_date.into()),
            ],
        }
    }

    pub(crate) fn sha256_hex(bytes: &[u8]) -> String {
        Self::hex(&Sha256::digest(bytes))
    }

    fn hmac_sha256(key: &[u8], msg: &[u8]) -> [u8; 32] {
        let mut block = [0u8; 64];
        if key.len() > 64 {
            block[..32].copy_from_slice(&Sha256::digest(key));
        } else {
            block[..key.len()].copy_from_slice(key);
        }
        let mut ipad = [0x36u8; 64];
        let mut opad = [0x5cu8; 64];
        for i in 0..64 {
            ipad[i] ^= block[i];
            opad[i] ^= block[i];
        }
        let mut inner = Sha256::new();
        inner.update(ipad);
        inner.update(msg);
        let inner_hash = inner.finalize();
        let mut outer = Sha256::new();
        outer.update(opad);
        outer.update(inner_hash);
        outer.finalize().into()
    }

    fn hex(bytes: &[u8]) -> String {
        let mut out = String::with_capacity(bytes.len() * 2);
        for b in bytes {
            out.push_str(&format!("{b:02x}"));
        }
        out
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DemoCdnManifest {
    pub media_base_url: String,
    pub assets: Vec<(String, &'static str)>,
}

impl DemoCdnManifest {
    pub(crate) fn parse_demos_ron(source: &str) -> Result<Self, String> {
        let mut base_url = String::new();
        let mut seen = BTreeSet::new();
        let mut assets = Vec::new();
        for raw_line in source.lines() {
            let line = raw_line.trim();
            if let Some(rest) = line.strip_prefix("media_base_url:")
                && let Some(val) = Self::extract_quoted(rest)
            {
                base_url = val.trim_end_matches('/').to_owned();
            } else if let Some(rest) = line.strip_prefix("r2_key:")
                && let Some(key) = Self::extract_quoted(rest)
            {
                let clean = key.trim_start_matches('/').to_owned();
                if seen.insert(clean.clone()) {
                    assets.push((clean, "video/mp4"));
                }
            } else if let Some(rest) = line.strip_prefix("poster_r2_key:")
                && let Some(key) = Self::extract_quoted(rest)
            {
                let clean = key.trim_start_matches('/').to_owned();
                if seen.insert(clean.clone()) {
                    assets.push((clean, "image/jpeg"));
                }
            }
        }
        if base_url.is_empty() {
            return Err("demos manifest missing media_base_url".into());
        }
        Ok(Self {
            media_base_url: base_url,
            assets,
        })
    }

    fn extract_quoted(fragment: &str) -> Option<&str> {
        let start = fragment.find('"')? + 1;
        let rest = &fragment[start..];
        let end = rest.find('"')?;
        let val = &rest[..end];
        (!val.is_empty()).then_some(val)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hmac_sha256_matches_rfc_4231_test_case_2() {
        let digest = SigV4Signer::hmac_sha256(b"Jefe", b"what do ya want for nothing?");
        assert_eq!(
            SigV4Signer::hex(&digest),
            "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
        );
    }

    #[test]
    fn sigv4_signer_builds_immutable_r2_put_request() {
        let creds = R2Credentials {
            account_id: "acc123".into(),
            bucket: "vmux-media".into(),
            access_key_id: "AKID".into(),
            secret_access_key: "SECRET".into(),
            media_base_url: "https://cdn.example.com".into(),
        };
        let signed = SigV4Signer(&creds).sign_put(
            "/demos/hero-abcd1234.mp4",
            "video/mp4",
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
            "20261208T120000Z",
        );
        assert_eq!(
            signed.url,
            "https://acc123.r2.cloudflarestorage.com/vmux-media/demos/hero-abcd1234.mp4"
        );
        let auth = signed
            .headers
            .iter()
            .find(|(k, _)| k == "Authorization")
            .map(|(_, v)| v.as_str())
            .unwrap();
        assert!(auth.starts_with(
            "AWS4-HMAC-SHA256 Credential=AKID/20261208/auto/s3/aws4_request, SignedHeaders=cache-control;content-type;host;x-amz-content-sha256;x-amz-date, Signature="
        ));
        assert_eq!(auth.rsplit('=').next().unwrap().len(), 64);
    }

    #[test]
    fn sigv4_signer_handles_short_and_multibyte_amz_date_without_panicking() {
        let creds = R2Credentials {
            account_id: "acc123".into(),
            bucket: "vmux-media".into(),
            access_key_id: "AKID".into(),
            secret_access_key: "SECRET".into(),
            media_base_url: "https://cdn.example.com".into(),
        };
        for (input, expected_stamp) in
            [("令和6年12月", "令和6"), ("a🔥🔥", "a🔥"), ("2026", "2026")]
        {
            let signed = SigV4Signer(&creds).sign_put("/k", "text/plain", "abc", input);
            let auth = signed
                .headers
                .iter()
                .find(|(k, _)| k == "Authorization")
                .map(|(_, v)| v.as_str())
                .unwrap();
            assert!(
                auth.contains(&format!(
                    "Credential=AKID/{expected_stamp}/auto/s3/aws4_request"
                )),
                "unexpected auth header for {input}: {auth}"
            );
        }
    }

    #[test]
    fn demo_cdn_manifest_extracts_base_url_and_all_r2_assets() {
        let raw = r#"(
            media_base_url: "https://cdn.example.com/",
            hero: (
                r2_key: Some("demos/hero-1.mp4"),
                poster_r2_key: Some("demos/hero-1.jpg"),
            ),
            use_cases: [
                (
                    r2_key: Some("demos/shop-2.mp4"),
                    poster_r2_key: Some("demos/shop-2.jpg"),
                ),
            ],
        )"#;
        let parsed = DemoCdnManifest::parse_demos_ron(raw).unwrap();
        assert_eq!(parsed.media_base_url, "https://cdn.example.com");
        assert_eq!(
            parsed.assets,
            vec![
                ("demos/hero-1.mp4".into(), "video/mp4"),
                ("demos/hero-1.jpg".into(), "image/jpeg"),
                ("demos/shop-2.mp4".into(), "video/mp4"),
                ("demos/shop-2.jpg".into(), "image/jpeg"),
            ]
        );
    }
}
