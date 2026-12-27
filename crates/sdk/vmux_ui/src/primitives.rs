use dioxus::core::AttributeValue;
use dioxus::prelude::*;

pub use interactive::{ActionButton, ScrollBox, TextField};
pub use layout::{Column, KeyHint, Row, Stack, SurfaceBadge, SurfaceDivider, SurfaceText};
pub use overlay::SurfaceModal;

mod html_classes;
mod interactive;
mod layout;
mod overlay;

#[derive(Default)]
pub struct Attributes(Vec<Attribute>);

impl Attributes {
    pub fn new() -> Self {
        Self(Vec::new())
    }

    pub fn class(mut self, value: impl Into<String>) -> Self {
        self.0
            .push(Attribute::new("class", value.into(), None, false));
        self
    }

    pub fn style(mut self, value: impl Into<String>) -> Self {
        self.0
            .push(Attribute::new("style", value.into(), None, false));
        self
    }

    pub fn attr(mut self, name: &'static str, value: impl Into<String>) -> Self {
        self.0.push(Attribute::new(name, value.into(), None, false));
        self
    }

    pub fn attrs<I, V>(mut self, entries: I) -> Self
    where
        I: IntoIterator<Item = (&'static str, V)>,
        V: Into<String>,
    {
        for (name, value) in entries {
            self.0.push(Attribute::new(name, value.into(), None, false));
        }
        self
    }

    pub fn merge(self, extra: Vec<Attribute>) -> Vec<Attribute> {
        Self::merge_all(vec![self.0, extra])
    }

    pub fn merge_all(lists: Vec<Vec<Attribute>>) -> Vec<Attribute> {
        let mut merged: Vec<Attribute> = Vec::new();
        for list in lists {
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
        let base = Attributes::new()
            .class("base")
            .style("color:red")
            .attr("data-slot", "card")
            .attr("id", "first");
        let extra = Vec::from(
            Attributes::new()
                .class("override")
                .style("margin:0")
                .attr("id", "second"),
        );
        let merged = base.merge(extra);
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
