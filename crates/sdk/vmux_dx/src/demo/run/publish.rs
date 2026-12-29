use std::collections::BTreeSet;
use std::str::FromStr;

use sha2::{Digest, Sha256};

const CACHE_CONTROL: &str = "public, max-age=31536000, immutable";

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

pub(crate) struct Sha256Hex<'a>(pub &'a [u8]);

impl From<Sha256Hex<'_>> for String {
    fn from(Sha256Hex(bytes): Sha256Hex<'_>) -> Self {
        let digest = Sha256::digest(bytes);
        let mut out = String::with_capacity(digest.len() * 2);
        for b in digest {
            out.push_str(&format!("{b:02x}"));
        }
        out
    }
}

pub(crate) struct SigV4Signer<'a> {
    pub creds: &'a R2Credentials,
    pub key: &'a str,
    pub content_type: &'a str,
    pub payload_sha256: &'a str,
    pub amz_date: &'a str,
}

impl From<SigV4Signer<'_>> for SignedPut {
    fn from(req: SigV4Signer<'_>) -> Self {
        let SigV4Signer {
            creds,
            key,
            content_type,
            payload_sha256,
            amz_date,
        } = req;
        let clean_key = key.trim_start_matches('/');
        let date_stamp = amz_date
            .get(..amz_date.floor_char_boundary(amz_date.len().min(8)))
            .unwrap_or_default();
        let host = format!("{}.r2.cloudflarestorage.com", creds.account_id);
        let canonical_uri = format!("/{}/{}", creds.bucket, clean_key);
        let canonical_headers = format!(
            "cache-control:{CACHE_CONTROL}\ncontent-type:{content_type}\nhost:{host}\nx-amz-content-sha256:{payload_sha256}\nx-amz-date:{amz_date}\n",
        );
        let signed_headers = "cache-control;content-type;host;x-amz-content-sha256;x-amz-date";
        let canonical_request = format!(
            "PUT\n{canonical_uri}\n\n{canonical_headers}\n{signed_headers}\n{payload_sha256}"
        );
        let scope = format!("{date_stamp}/auto/s3/aws4_request");
        let string_to_sign = format!(
            "AWS4-HMAC-SHA256\n{amz_date}\n{scope}\n{}",
            String::from(Sha256Hex(canonical_request.as_bytes()))
        );
        let hmac_sha256 = |key: &[u8], msg: &[u8]| -> [u8; 32] {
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
        };
        let k_date = hmac_sha256(
            format!("AWS4{}", creds.secret_access_key).as_bytes(),
            date_stamp.as_bytes(),
        );
        let k_region = hmac_sha256(&k_date, b"auto");
        let k_service = hmac_sha256(&k_region, b"s3");
        let k_signing = hmac_sha256(&k_service, b"aws4_request");
        let digest = hmac_sha256(&k_signing, string_to_sign.as_bytes());
        let mut sig = String::with_capacity(64);
        for b in digest {
            sig.push_str(&format!("{b:02x}"));
        }
        let auth = format!(
            "AWS4-HMAC-SHA256 Credential={}/{scope}, SignedHeaders={signed_headers}, Signature={sig}",
            creds.access_key_id
        );
        Self {
            url: format!("https://{host}{canonical_uri}"),
            headers: vec![
                ("Authorization".into(), auth),
                ("Cache-Control".into(), CACHE_CONTROL.into()),
                ("Content-Type".into(), content_type.into()),
                ("x-amz-content-sha256".into(), payload_sha256.into()),
                ("x-amz-date".into(), amz_date.into()),
            ],
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DemoCdnManifest {
    pub media_base_url: String,
    pub assets: Vec<(String, &'static str)>,
}

impl FromStr for DemoCdnManifest {
    type Err = String;

    fn from_str(source: &str) -> Result<Self, Self::Err> {
        let extract_quoted: fn(&str) -> Option<&str> = |fragment| {
            let (_, rest) = fragment.split_once('"')?;
            let (val, _) = rest.split_once('"')?;
            (!val.is_empty()).then_some(val)
        };
        let mut base_url = String::new();
        let mut seen = BTreeSet::new();
        let mut assets = Vec::new();
        for raw_line in source.lines() {
            let line = raw_line.trim();
            if let Some(rest) = line.strip_prefix("media_base_url:")
                && let Some(val) = extract_quoted(rest)
            {
                base_url = val.trim_end_matches('/').to_owned();
            } else if let Some(rest) = line.strip_prefix("r2_key:")
                && let Some(key) = extract_quoted(rest)
            {
                let clean = key.trim_start_matches('/').to_owned();
                if seen.insert(clean.clone()) {
                    assets.push((clean, "video/mp4"));
                }
            } else if let Some(rest) = line.strip_prefix("poster_r2_key:")
                && let Some(key) = extract_quoted(rest)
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
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sigv4_signer_builds_immutable_r2_put_request() {
        let creds = R2Credentials {
            account_id: "acc123".into(),
            bucket: "vmux-media".into(),
            access_key_id: "AKID".into(),
            secret_access_key: "SECRET".into(),
            media_base_url: "https://cdn.example.com".into(),
        };
        let signed = SignedPut::from(SigV4Signer {
            creds: &creds,
            key: "/demos/hero-abcd1234.mp4",
            content_type: "video/mp4",
            payload_sha256: "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
            amz_date: "20261208T120000Z",
        });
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
        assert_eq!(
            auth,
            "AWS4-HMAC-SHA256 Credential=AKID/20261208/auto/s3/aws4_request, SignedHeaders=cache-control;content-type;host;x-amz-content-sha256;x-amz-date, Signature=38a3b033fbece2deb4df959ea07aeded2a17362719b1a28727f6678fe5d1bb93"
        );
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
            let signed = SignedPut::from(SigV4Signer {
                creds: &creds,
                key: "/k",
                content_type: "text/plain",
                payload_sha256: "abc",
                amz_date: input,
            });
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
        let parsed: DemoCdnManifest = raw.parse().unwrap();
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
