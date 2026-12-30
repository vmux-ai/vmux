use std::str;

pub struct BinIpcEnvelope(Vec<u8>);

impl BinIpcEnvelope {
    pub const MAGIC: &'static [u8] = b"vmux-bin-ipc-v1\0";
}

impl From<(&str, &[u8])> for BinIpcEnvelope {
    fn from((id, payload): (&str, &[u8])) -> Self {
        let id_bytes = id.as_bytes();
        let id_len = u32::try_from(id_bytes.len()).expect("bin ipc id too long");
        let mut encoded =
            Vec::with_capacity(Self::MAGIC.len() + 4 + id_bytes.len() + payload.len());
        encoded.extend_from_slice(Self::MAGIC);
        encoded.extend_from_slice(&id_len.to_le_bytes());
        encoded.extend_from_slice(id_bytes);
        encoded.extend_from_slice(payload);
        Self(encoded)
    }
}

impl AsRef<[u8]> for BinIpcEnvelope {
    fn as_ref(&self) -> &[u8] {
        &self.0
    }
}

impl TryFrom<&[u8]> for BinIpcEnvelope {
    type Error = ();

    fn try_from(bytes: &[u8]) -> Result<Self, Self::Error> {
        let id_len_start = Self::MAGIC.len();
        let id_start = id_len_start + 4;
        if bytes.len() < id_start || !bytes.starts_with(Self::MAGIC) {
            return Err(());
        }
        let id_len =
            u32::from_le_bytes(bytes[id_len_start..id_start].try_into().map_err(|_| ())?) as usize;
        let payload_start = id_start.checked_add(id_len).ok_or(())?;
        if bytes.len() < payload_start {
            return Err(());
        }
        let _ = str::from_utf8(&bytes[id_start..payload_start]).map_err(|_| ())?;
        Ok(Self(bytes.to_vec()))
    }
}

impl From<BinIpcEnvelope> for (String, Vec<u8>) {
    fn from(envelope: BinIpcEnvelope) -> Self {
        let id_len_start = BinIpcEnvelope::MAGIC.len();
        let id_start = id_len_start + 4;
        let id_len = u32::from_le_bytes(
            envelope.0[id_len_start..id_start]
                .try_into()
                .expect("validated bin ipc envelope id len"),
        ) as usize;
        let payload_start = id_start + id_len;
        let id = str::from_utf8(&envelope.0[id_start..payload_start])
            .expect("validated bin ipc envelope id")
            .to_string();
        (id, envelope.0[payload_start..].to_vec())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bin_ipc_envelope_preserves_id_and_payload_in_single_buffer() {
        let id = "vmux_command::event::CommandBarRequest";
        let payload = [1, 2, 3, 4];

        let envelope = BinIpcEnvelope::from((id, payload.as_slice()));
        let encoded = envelope.as_ref();
        let id_len_start = BinIpcEnvelope::MAGIC.len();
        let id_start = id_len_start + 4;
        let payload_start = id_start + id.len();
        let id_len = u32::from_le_bytes(
            encoded[id_len_start..id_start]
                .try_into()
                .expect("id len bytes"),
        );

        assert!(encoded.starts_with(BinIpcEnvelope::MAGIC));
        assert_eq!(id_len, id.len() as u32);
        assert_eq!(&encoded[id_start..payload_start], id.as_bytes());
        assert_eq!(&encoded[payload_start..], payload);
    }

    #[test]
    fn decode_recovers_what_new_framed_and_rejects_anything_else() {
        let id = "vmux_command::event::CommandBarRequest";
        let envelope = BinIpcEnvelope::from((id, [1, 2, 3, 4].as_slice()));

        let decoded = BinIpcEnvelope::try_from(envelope.as_ref()).expect("envelope");
        let (decoded_id, payload) = <(String, Vec<u8>)>::from(decoded);

        assert_eq!(decoded_id, id);
        assert_eq!(payload, vec![1, 2, 3, 4]);
        assert!(BinIpcEnvelope::try_from([1, 2, 3].as_slice()).is_err());
        assert!(BinIpcEnvelope::try_from(&envelope.as_ref()[..8]).is_err());
    }
}
