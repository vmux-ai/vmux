use bevy_ecs::component::Component;

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct When(Vec<WhenTerm>);

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct WhenTerm {
    key: String,
    negated: bool,
}

impl When {
    pub fn parse(text: &str) -> Option<Self> {
        let mut terms = Vec::new();
        for term in text.split("&&") {
            let term = term.trim();
            let (negated, key) = match term.strip_prefix('!') {
                Some(rest) => (true, rest.trim()),
                None => (false, term),
            };
            if key.is_empty() {
                return None;
            }
            terms.push(WhenTerm {
                key: key.to_string(),
                negated,
            });
        }
        (!terms.is_empty()).then_some(Self(terms))
    }

    pub fn normalized(&self) -> String {
        let mut terms: Vec<String> = self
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
        terms.join(" && ")
    }

    pub fn specificity(&self) -> usize {
        self.0.len()
    }

    pub fn matches_keys(&self, keys: &std::collections::BTreeSet<String>) -> bool {
        self.0
            .iter()
            .all(|term| keys.contains(&term.key) != term.negated)
    }

    pub fn matches(&self, context: &KeyContext) -> bool {
        self.matches_keys(&context.0)
    }
}

impl std::fmt::Display for When {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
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
pub struct KeyContext(pub std::collections::BTreeSet<String>);

impl KeyContext {
    pub const NONE: &'static Self = &Self(std::collections::BTreeSet::new());
}

impl FromIterator<String> for KeyContext {
    fn from_iter<I: IntoIterator<Item = String>>(keys: I) -> Self {
        Self(keys.into_iter().collect())
    }
}
