use bevy_ecs::prelude::*;
use bevy_reflect::Reflect;

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Reflect)]
#[reflect(Component)]
#[type_path = "vmux_session"]
pub struct Revision(pub u64);

impl Revision {
    pub const fn next(self) -> Option<Self> {
        match self.0.checked_add(1) {
            Some(value) => Some(Self(value)),
            None => None,
        }
    }

    pub const fn saturating_next(self) -> Self {
        Self(self.0.saturating_add(1))
    }
}

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq, Reflect)]
#[reflect(Component)]
#[type_path = "vmux_session"]
pub struct BaseRevision(pub u64);

#[cfg(test)]
mod tests {
    use bevy_reflect::serde::ReflectDeserializer;
    use bevy_reflect::{FromReflect, TypeRegistry};
    use ron::de::Deserializer;
    use serde::de::DeserializeSeed;

    use super::*;

    #[test]
    fn stored_session_revisions_keep_their_existing_reflection_format() {
        let mut registry = TypeRegistry::default();
        registry.register::<Revision>();
        registry.register::<BaseRevision>();
        let mut revision = Deserializer::from_str(r#"{"vmux_session::Revision": (17)}"#).unwrap();
        let restored = ReflectDeserializer::new(&registry)
            .deserialize(&mut revision)
            .unwrap();
        assert_eq!(
            Revision::from_reflect(restored.as_ref()),
            Some(Revision(17))
        );
        let mut base = Deserializer::from_str(r#"{"vmux_session::BaseRevision": (16)}"#).unwrap();
        let restored = ReflectDeserializer::new(&registry)
            .deserialize(&mut base)
            .unwrap();
        assert_eq!(
            BaseRevision::from_reflect(restored.as_ref()),
            Some(BaseRevision(16))
        );
    }
}
