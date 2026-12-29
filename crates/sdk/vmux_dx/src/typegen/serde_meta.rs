use syn::meta::ParseNestedMeta;
use syn::token::Paren;
use syn::{Attribute, Expr, Lit, Token};

use crate::typegen::case::CaseConvention;
use crate::typegen::schema::TypegenError;

struct SerdeMetaValue {
    text: Option<String>,
}

impl TryFrom<&ParseNestedMeta<'_>> for SerdeMetaValue {
    type Error = TypegenError;

    fn try_from(meta: &ParseNestedMeta<'_>) -> Result<Self, Self::Error> {
        if meta.input.peek(Token![=]) {
            let value = meta
                .value()
                .and_then(|stream| stream.parse::<Lit>())
                .map_err(|error| TypegenError::from(format!("invalid serde literal: {error}")))?;
            let text = match value {
                Lit::Str(lit) => Some(lit.value()),
                _ => None,
            };
            return Ok(Self { text });
        }
        if meta.input.peek(Paren) {
            let mut text = None;
            meta.parse_nested_meta(|nested| {
                if nested.path.is_ident("serialize")
                    && nested.input.peek(Token![=])
                    && let Ok(Lit::Str(lit)) = nested.value()?.parse::<Lit>()
                {
                    text = Some(lit.value());
                } else if nested.input.peek(Token![=]) {
                    let _ = nested.value()?.parse::<Expr>();
                }
                Ok(())
            })
            .map_err(|error| TypegenError::from(format!("invalid serde nested meta: {error}")))?;
            return Ok(Self { text });
        }
        Ok(Self { text: None })
    }
}

#[derive(Default)]
pub(crate) struct SerdeMetaScanner {
    pub(crate) rename: Option<String>,
    pub(crate) rename_all: Option<CaseConvention>,
    pub(crate) rename_all_fields: Option<CaseConvention>,
    pub(crate) tag: Option<String>,
    pub(crate) content: Option<String>,
    pub(crate) untagged: bool,
    pub(crate) transparent: bool,
    pub(crate) skip: bool,
    pub(crate) flatten: bool,
    pub(crate) optional_on_none: bool,
}

impl TryFrom<&[Attribute]> for SerdeMetaScanner {
    type Error = TypegenError;

    fn try_from(attrs: &[Attribute]) -> Result<Self, Self::Error> {
        let mut scanner = Self::default();
        for attr in attrs {
            if !attr.path().is_ident("serde") {
                continue;
            }
            let mut parse_error: Option<TypegenError> = None;
            let result = attr.parse_nested_meta(|meta| {
                let outcome: Result<(), TypegenError> = if meta.path.is_ident("rename") {
                    SerdeMetaValue::try_from(&meta).map(|v| {
                        if let Some(value) = v.text {
                            scanner.rename = Some(value);
                        }
                    })
                } else if meta.path.is_ident("rename_all") {
                    SerdeMetaValue::try_from(&meta).and_then(|v| {
                        if let Some(value) = v.text {
                            scanner.rename_all = Some(CaseConvention::try_from(value.as_str())?);
                        }
                        Ok(())
                    })
                } else if meta.path.is_ident("rename_all_fields") {
                    SerdeMetaValue::try_from(&meta).and_then(|v| {
                        if let Some(value) = v.text {
                            scanner.rename_all_fields =
                                Some(CaseConvention::try_from(value.as_str())?);
                        }
                        Ok(())
                    })
                } else if meta.path.is_ident("tag") {
                    SerdeMetaValue::try_from(&meta).map(|v| scanner.tag = v.text)
                } else if meta.path.is_ident("content") {
                    SerdeMetaValue::try_from(&meta).map(|v| scanner.content = v.text)
                } else if meta.path.is_ident("untagged") {
                    scanner.untagged = true;
                    Ok(())
                } else if meta.path.is_ident("transparent") {
                    scanner.transparent = true;
                    Ok(())
                } else if meta.path.is_ident("skip") || meta.path.is_ident("skip_serializing") {
                    scanner.skip = true;
                    Ok(())
                } else if meta.path.is_ident("flatten") {
                    scanner.flatten = true;
                    Ok(())
                } else if meta.path.is_ident("skip_serializing_if") {
                    SerdeMetaValue::try_from(&meta).map(|v| {
                        if v.text.is_some_and(|path_str| path_str.contains("is_none")) {
                            scanner.optional_on_none = true;
                        }
                    })
                } else if meta.input.peek(Token![=]) {
                    meta.value()
                        .and_then(|stream| stream.parse::<Expr>())
                        .map(|_| ())
                        .map_err(|e| TypegenError::from(format!("invalid serde value: {e}")))
                } else if meta.input.peek(Paren) {
                    meta.parse_nested_meta(|nested| {
                        if nested.input.peek(Token![=]) {
                            let _ = nested.value()?.parse::<Expr>();
                        }
                        Ok(())
                    })
                    .map_err(|e| TypegenError::from(format!("invalid serde list: {e}")))
                } else {
                    Ok(())
                };
                if let Err(err) = outcome {
                    parse_error = Some(err);
                }
                Ok(())
            });
            if let Some(err) = parse_error {
                return Err(err);
            }
            result
                .map_err(|error| TypegenError::from(format!("invalid serde attribute: {error}")))?;
        }
        Ok(scanner)
    }
}
