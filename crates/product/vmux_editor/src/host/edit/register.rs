use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum RegisterKind {
    #[default]
    Charwise,
    Linewise,
    Blockwise,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct RegisterValue {
    pub text: String,
    pub kind: RegisterKind,
}

impl From<String> for RegisterValue {
    fn from(text: String) -> Self {
        Self {
            text,
            kind: RegisterKind::Charwise,
        }
    }
}

impl From<&str> for RegisterValue {
    fn from(text: &str) -> Self {
        Self::from(text.to_string())
    }
}

#[derive(bevy_ecs::prelude::Component, Default)]
pub struct Registers {
    pub slots: BTreeMap<char, RegisterValue>,
    pub clipboard_shadow: String,
}

impl Registers {
    pub const UNNAMED: char = '"';
    pub const BLACKHOLE: char = '_';
    pub const SMALL_DELETE: char = '-';
}

pub struct RegisterLookup<'a>(pub Option<&'a RegisterValue>);

impl<'a> From<(&'a Registers, Option<char>)> for RegisterLookup<'a> {
    fn from((registers, name): (&'a Registers, Option<char>)) -> Self {
        let name = name.unwrap_or(Registers::UNNAMED);
        if name == Registers::BLACKHOLE {
            return Self(None);
        }
        let name = if matches!(name, '+' | '*') {
            Registers::UNNAMED
        } else {
            name
        };
        Self(registers.slots.get(&name.to_ascii_lowercase()))
    }
}

struct NamedRegisterWrite;

impl From<(&mut Registers, char, RegisterValue)> for NamedRegisterWrite {
    fn from((registers, name, value): (&mut Registers, char, RegisterValue)) -> Self {
        let lower = name.to_ascii_lowercase();
        if name.is_ascii_uppercase()
            && let Some(existing) = registers.slots.get(&lower)
        {
            let mut merged = existing.clone();
            if merged.kind == RegisterKind::Linewise && !merged.text.ends_with('\n') {
                merged.text.push('\n');
            }
            merged.text.push_str(&value.text);
            if value.kind == RegisterKind::Linewise {
                merged.kind = RegisterKind::Linewise;
            }
            registers.slots.insert(lower, merged);
            return Self;
        }
        registers.slots.insert(lower, value);
        Self
    }
}

pub struct RegisterYank;

impl From<(&mut Registers, Option<char>, RegisterValue)> for RegisterYank {
    fn from((registers, name, value): (&mut Registers, Option<char>, RegisterValue)) -> Self {
        if name == Some(Registers::BLACKHOLE) {
            return Self;
        }
        match name {
            Some(name) if !matches!(name, '+' | '*') => {
                let _ = NamedRegisterWrite::from((&mut *registers, name, value.clone()));
            }
            _ => {
                registers.slots.insert('0', value.clone());
            }
        }
        registers.slots.insert(Registers::UNNAMED, value);
        Self
    }
}

pub struct RegisterDelete;

impl From<(&mut Registers, Option<char>, RegisterValue)> for RegisterDelete {
    fn from((registers, name, value): (&mut Registers, Option<char>, RegisterValue)) -> Self {
        if name == Some(Registers::BLACKHOLE) {
            return Self;
        }
        match name {
            Some(name) if !matches!(name, '+' | '*') => {
                let _ = NamedRegisterWrite::from((&mut *registers, name, value.clone()));
            }
            _ => {
                let ring = value.kind == RegisterKind::Linewise || value.text.contains('\n');
                if ring {
                    for slot in ('1'..='8').rev() {
                        let next = char::from(slot as u8 + 1);
                        if let Some(existing) = registers.slots.get(&slot).cloned() {
                            registers.slots.insert(next, existing);
                        }
                    }
                    registers.slots.insert('1', value.clone());
                } else {
                    registers
                        .slots
                        .insert(Registers::SMALL_DELETE, value.clone());
                }
            }
        }
        registers.slots.insert(Registers::UNNAMED, value);
        Self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn yank_populates_unnamed_and_zero() {
        let mut r = Registers::default();
        let _ = RegisterYank::from((&mut r, None, RegisterValue::from("hi")));
        assert_eq!(RegisterLookup::from((&r, None)).0.unwrap().text, "hi");
        assert_eq!(RegisterLookup::from((&r, Some('0'))).0.unwrap().text, "hi");
    }

    #[test]
    fn linewise_delete_shifts_the_numbered_ring() {
        let mut r = Registers::default();
        let _ = RegisterDelete::from((
            &mut r,
            None,
            RegisterValue {
                text: "first\n".into(),
                kind: RegisterKind::Linewise,
            },
        ));
        let _ = RegisterDelete::from((
            &mut r,
            None,
            RegisterValue {
                text: "second\n".into(),
                kind: RegisterKind::Linewise,
            },
        ));
        assert_eq!(
            RegisterLookup::from((&r, Some('1'))).0.unwrap().text,
            "second\n"
        );
        assert_eq!(
            RegisterLookup::from((&r, Some('2'))).0.unwrap().text,
            "first\n"
        );
        assert_eq!(RegisterLookup::from((&r, None)).0.unwrap().text, "second\n");
    }

    #[test]
    fn small_delete_avoids_the_numbered_ring() {
        let mut r = Registers::default();
        let _ = RegisterDelete::from((&mut r, None, RegisterValue::from("ab")));
        assert_eq!(
            RegisterLookup::from((&r, Some(Registers::SMALL_DELETE)))
                .0
                .unwrap()
                .text,
            "ab"
        );
        assert!(RegisterLookup::from((&r, Some('1'))).0.is_none());
    }

    #[test]
    fn blackhole_discards_without_touching_unnamed() {
        let mut r = Registers::default();
        let _ = RegisterYank::from((&mut r, None, RegisterValue::from("keep")));
        let _ = RegisterDelete::from((
            &mut r,
            Some(Registers::BLACKHOLE),
            RegisterValue::from("gone"),
        ));
        assert_eq!(RegisterLookup::from((&r, None)).0.unwrap().text, "keep");
    }

    #[test]
    fn uppercase_register_appends() {
        let mut r = Registers::default();
        let _ = RegisterYank::from((&mut r, Some('a'), RegisterValue::from("one")));
        let _ = RegisterYank::from((&mut r, Some('A'), RegisterValue::from("two")));
        assert_eq!(
            RegisterLookup::from((&r, Some('a'))).0.unwrap().text,
            "onetwo"
        );
    }

    #[test]
    fn yank_to_a_named_register_keeps_zero_untouched() {
        let mut r = Registers::default();
        let _ = RegisterYank::from((&mut r, None, RegisterValue::from("zero")));
        let _ = RegisterYank::from((&mut r, Some('b'), RegisterValue::from("named")));
        assert_eq!(
            RegisterLookup::from((&r, Some('0'))).0.unwrap().text,
            "zero"
        );
        assert_eq!(
            RegisterLookup::from((&r, Some('b'))).0.unwrap().text,
            "named"
        );
        assert_eq!(RegisterLookup::from((&r, None)).0.unwrap().text, "named");
    }
}
