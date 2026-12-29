pub use vmux_ecs::channel::wire::process_id::ProcessId;

#[cfg(test)]
mod tests {
    use rkyv::rancor;

    use super::*;

    #[test]
    fn process_id_rkyv_roundtrip() {
        let original = ProcessId::default();
        let bytes = rkyv::to_bytes::<rancor::Error>(&original).expect("serialize");
        let recovered = rkyv::from_bytes::<ProcessId, rancor::Error>(&bytes).expect("deserialize");
        assert_eq!(original, recovered);
    }

    #[test]
    fn process_id_display_and_parse_roundtrip() {
        let original = ProcessId::default();
        let s = original.to_string();
        let parsed: ProcessId = s.parse().expect("parse");
        assert_eq!(original, parsed);
    }
}
