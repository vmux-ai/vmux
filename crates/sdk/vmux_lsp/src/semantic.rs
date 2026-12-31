pub struct SemanticLegend {
    kinds: Vec<Option<SemanticKind>>,
}

impl SemanticLegend {
    pub const TOKEN_TYPES: &[&str] = &[
        "namespace",
        "type",
        "class",
        "enum",
        "interface",
        "struct",
        "typeParameter",
        "parameter",
        "variable",
        "property",
        "enumMember",
        "function",
        "method",
        "macro",
        "keyword",
        "comment",
        "string",
        "number",
        "operator",
        "lifetime",
    ];
}

impl TryFrom<&lsp_types::ServerCapabilities> for SemanticLegend {
    type Error = ();

    fn try_from(capabilities: &lsp_types::ServerCapabilities) -> Result<Self, Self::Error> {
        let provider = capabilities.semantic_tokens_provider.as_ref().ok_or(())?;
        let legend = match provider {
            lsp_types::SemanticTokensServerCapabilities::SemanticTokensOptions(o) => &o.legend,
            lsp_types::SemanticTokensServerCapabilities::SemanticTokensRegistrationOptions(o) => {
                &o.semantic_tokens_options.legend
            }
        };
        let kinds = legend
            .token_types
            .iter()
            .map(|t| SemanticKind::try_from(t.as_str()).ok())
            .collect();
        Ok(Self { kinds })
    }
}

pub struct DeltaTokens<'a> {
    pub legend: &'a SemanticLegend,
    pub data: &'a [u32],
}

impl From<DeltaTokens<'_>> for Vec<SemanticToken> {
    fn from(input: DeltaTokens<'_>) -> Self {
        let mut out = Vec::with_capacity(input.data.len() / 5);
        let mut line = 0u32;
        let mut start = 0u32;
        for entry in input.data.chunks_exact(5) {
            let (delta_line, delta_start, length, kind) = (entry[0], entry[1], entry[2], entry[3]);
            let Some(next_line) = line.checked_add(delta_line) else {
                break;
            };
            let Some(next_start) = (if delta_line == 0 {
                start.checked_add(delta_start)
            } else {
                Some(delta_start)
            }) else {
                break;
            };
            line = next_line;
            start = next_start;
            if length == 0 {
                continue;
            }
            let Some(Some(kind)) = input.legend.kinds.get(kind as usize).copied() else {
                continue;
            };
            out.push(SemanticToken {
                line,
                utf16_start: start,
                utf16_len: length,
                kind,
            });
        }
        out
    }
}

#[derive(Clone, Copy)]
pub struct SemanticToken {
    pub line: u32,
    pub utf16_start: u32,
    pub utf16_len: u32,
    pub kind: SemanticKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SemanticKind {
    Type,
    Function,
    Macro,
    Namespace,
    EnumMember,
    Lifetime,
    Parameter,
}

impl SemanticKind {
    pub const ALL: [Self; 7] = [
        Self::Type,
        Self::Function,
        Self::Macro,
        Self::Namespace,
        Self::EnumMember,
        Self::Lifetime,
        Self::Parameter,
    ];
}

impl AsRef<str> for SemanticKind {
    fn as_ref(&self) -> &str {
        match self {
            Self::Type => "entity.name.type",
            Self::Function => "entity.name.function",
            Self::Macro => "entity.name.function.macro",
            Self::Namespace => "entity.name.namespace",
            Self::EnumMember => "variable.other.enummember",
            Self::Lifetime => "storage.modifier.lifetime",
            Self::Parameter => "variable.parameter",
        }
    }
}

impl TryFrom<&str> for SemanticKind {
    type Error = ();

    fn try_from(name: &str) -> Result<Self, Self::Error> {
        Ok(match name {
            "type" | "struct" | "class" | "enum" | "interface" | "typeParameter" | "typeAlias"
            | "union" | "builtinType" => Self::Type,
            "function" | "method" => Self::Function,
            "macro" | "attributeBracket" | "derive" => Self::Macro,
            "namespace" | "module" => Self::Namespace,
            "enumMember" | "constant" => Self::EnumMember,
            "lifetime" | "label" => Self::Lifetime,
            "parameter" => Self::Parameter,
            _ => return Err(()),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    impl SemanticLegend {
        fn sample(types: &[&str]) -> Self {
            Self {
                kinds: types
                    .iter()
                    .map(|t| SemanticKind::try_from(*t).ok())
                    .collect(),
            }
        }
    }

    #[test]
    fn deltas_expand_to_absolute_positions() {
        let legend = SemanticLegend::sample(&["struct", "function"]);
        let tokens = Vec::from(DeltaTokens {
            legend: &legend,
            data: &[0, 4, 3, 0, 0, 0, 6, 2, 1, 0, 2, 1, 5, 0, 0],
        });
        let at: Vec<_> = tokens
            .iter()
            .map(|t| (t.line, t.utf16_start, t.utf16_len, t.kind))
            .collect();
        assert_eq!(
            at,
            vec![
                (0, 4, 3, SemanticKind::Type),
                (0, 10, 2, SemanticKind::Function),
                (2, 1, 5, SemanticKind::Type),
            ]
        );
    }

    #[test]
    fn a_type_the_legend_does_not_name_is_dropped() {
        let legend = SemanticLegend::sample(&["comment"]);
        assert!(
            Vec::from(DeltaTokens {
                legend: &legend,
                data: &[0, 0, 4, 0, 0],
            })
            .is_empty()
        );
    }

    #[test]
    fn a_token_type_beyond_the_legend_is_dropped_rather_than_panicking() {
        let legend = SemanticLegend::sample(&["struct"]);
        assert!(
            Vec::from(DeltaTokens {
                legend: &legend,
                data: &[0, 0, 4, 9, 0],
            })
            .is_empty()
        );
    }
}
