use std::collections::BTreeSet;
use std::fmt;
use std::str::FromStr;

use bevy_ecs::component::Component;

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct When(pub(crate) Vec<WhenTerm>);

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct WhenTerm {
    pub(crate) key: String,
    pub(crate) negated: bool,
}

impl TryFrom<&str> for When {
    type Error = ();

    fn try_from(text: &str) -> Result<Self, Self::Error> {
        let mut terms = Vec::new();
        for term in text.split("&&") {
            let term = term.trim();
            let (negated, key) = match term.strip_prefix('!') {
                Some(rest) => (true, rest.trim()),
                None => (false, term),
            };
            if key.is_empty() {
                return Err(());
            }
            terms.push(WhenTerm {
                key: key.to_string(),
                negated,
            });
        }
        if terms.is_empty() {
            return Err(());
        }
        Ok(Self(terms))
    }
}

impl FromStr for When {
    type Err = ();

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        Self::try_from(text)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NormalizedWhen(pub String);

impl From<&When> for NormalizedWhen {
    fn from(when: &When) -> Self {
        let mut terms: Vec<String> = when
            .0
            .iter()
            .map(|term| {
                if term.negated {
                    format!("!{}", term.key)
                } else {
                    term.key.clone()
                }
            })
            .collect();
        terms.sort();
        terms.dedup();
        Self(terms.join(" && "))
    }
}

impl fmt::Display for When {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (index, term) in self.0.iter().enumerate() {
            if index > 0 {
                formatter.write_str(" && ")?;
            }
            if term.negated {
                formatter.write_str("!")?;
            }
            formatter.write_str(&term.key)?;
        }
        Ok(())
    }
}

#[derive(Component, Debug, Clone, Default, PartialEq, Eq)]
pub struct KeyContext(pub BTreeSet<String>);

impl KeyContext {
    pub const NONE: &'static Self = &Self(BTreeSet::new());
}

impl FromIterator<String> for KeyContext {
    fn from_iter<I: IntoIterator<Item = String>>(keys: I) -> Self {
        Self(keys.into_iter().collect())
    }
}
