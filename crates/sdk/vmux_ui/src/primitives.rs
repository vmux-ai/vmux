use std::ops::Add;

use dioxus::core::AttributeValue;
use dioxus::prelude::*;

pub use interactive::{Pressable, ScrollView, TextInput};
pub use layout::{Column, Divider, KeyHint, Row, Text, View};
pub use overlay::Modal;

mod html_classes;
mod interactive;
mod layout;
mod overlay;

#[derive(Default)]
pub struct Attributes(pub Vec<Attribute>);

impl<const N: usize, V: Into<String>> From<[(&'static str, V); N]> for Attributes {
    fn from(entries: [(&'static str, V); N]) -> Self {
        Self(
            entries
                .into_iter()
                .map(|(name, value)| Attribute::new(name, value.into(), None, false))
                .collect(),
        )
    }
}

impl<V: Into<String>> From<(&'static str, V)> for Attributes {
    fn from((name, value): (&'static str, V)) -> Self {
        Self(vec![Attribute::new(name, value.into(), None, false)])
    }
}

impl<V: Into<String>> Extend<(&'static str, V)> for Attributes {
    fn extend<T: IntoIterator<Item = (&'static str, V)>>(&mut self, iter: T) {
        self.0.extend(
            iter.into_iter()
                .map(|(name, value)| Attribute::new(name, value.into(), None, false)),
        );
    }
}

impl Add<Vec<Attribute>> for Attributes {
    type Output = Vec<Attribute>;

    fn add(self, extra: Vec<Attribute>) -> Self::Output {
        let mut merged: Vec<Attribute> = Vec::new();
        for list in [self.0, extra] {
            for attr in list {
                let existing = merged.iter_mut().find(|current| {
                    current.name == attr.name && current.namespace == attr.namespace
                });
                let Some(current) = existing else {
                    merged.push(attr);
                    continue;
                };
                match (attr.name, &mut current.value, attr.value) {
                    ("class", AttributeValue::Text(left), AttributeValue::Text(right)) => {
                        if !right.is_empty() {
                            if !left.is_empty() {
                                left.push(' ');
                            }
                            left.push_str(&right);
                        }
                    }
                    ("style", AttributeValue::Text(left), AttributeValue::Text(right)) => {
                        if !right.is_empty() {
                            if !left.is_empty() && !left.trim_end().ends_with(';') {
                                left.push(';');
                            }
                            left.push_str(&right);
                        }
                    }
                    (_, target, replacement) => {
                        *target = replacement;
                    }
                }
            }
        }
        merged.sort_by(|left, right| {
            left.namespace
                .cmp(&right.namespace)
                .then_with(|| left.name.cmp(right.name))
        });
        merged
    }
}

impl From<Attributes> for Vec<Attribute> {
    fn from(attributes: Attributes) -> Self {
        attributes.0
    }
}

pub fn use_controlled_state<T: Clone + PartialEq + 'static>(
    prop: ReadSignal<Option<T>>,
    default: T,
    on_change: Callback<T>,
) -> (Memo<T>, Callback<T>) {
    let mut internal_value = use_signal(|| prop.cloned().unwrap_or(default));
    let value = use_memo(move || prop.cloned().unwrap_or_else(&*internal_value));
    let set_value = use_callback(move |next: T| {
        internal_value.set(next.clone());
        on_change.call(next);
    });
    (value, set_value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn attributes_merge_combines_classes_styles_and_overrides_scalars() {
        let base = Attributes::from([
            ("class", "base"),
            ("style", "color:red"),
            ("data-slot", "card"),
            ("id", "first"),
        ]);
        let extra = Vec::from(Attributes::from([
            ("class", "override"),
            ("style", "margin:0"),
            ("id", "second"),
        ]));
        let merged = base + extra;
        let value = |name: &str| {
            merged
                .iter()
                .find(|attr| attr.name == name)
                .map(|attr| match &attr.value {
                    AttributeValue::Text(text) => text.clone(),
                    _ => String::new(),
                })
        };
        assert_eq!(value("class").as_deref(), Some("base override"));
        assert_eq!(value("style").as_deref(), Some("color:red;margin:0"));
        assert_eq!(value("data-slot").as_deref(), Some("card"));
        assert_eq!(value("id").as_deref(), Some("second"));
        let names: Vec<&str> = merged.iter().map(|attr| attr.name).collect();
        assert_eq!(names, vec!["class", "data-slot", "id", "style"]);
    }
}
