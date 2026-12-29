#[vmux_api::contract(Eq)]
pub struct FileDirEntry {
    pub name: String,
    pub path: String,
    pub is_dir: bool,
}

#[cfg(test)]
mod tests {
    use rkyv::rancor;

    use super::*;

    #[test]
    fn file_dir_entry_rkyv_roundtrip() {
        let entry = FileDirEntry {
            name: "src".to_string(),
            path: "/tmp/repo/src".to_string(),
            is_dir: true,
        };
        let bytes = rkyv::to_bytes::<rancor::Error>(&entry).expect("serialize");
        let recovered =
            rkyv::from_bytes::<FileDirEntry, rancor::Error>(&bytes).expect("deserialize");
        assert_eq!(entry, recovered);
    }
}
