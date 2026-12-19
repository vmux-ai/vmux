use std::collections::{BTreeMap, BTreeSet};

use proc_macro2::{Span, TokenStream};
use quote::quote;
use syn::{LitStr, Visibility};

use super::{IdentName, SchemaKind, ToolEntry, ToolSchema};

pub(super) struct ToolsCodegen<'a> {
    tools: &'a [ToolEntry],
    vis: &'a Visibility,
}

impl<'a> ToolsCodegen<'a> {
    pub(super) fn new(tools: &'a [ToolEntry], vis: &'a Visibility) -> Self {
        Self { tools, vis }
    }

    pub(super) fn expand(&self) -> TokenStream {
        let mut structs = Vec::with_capacity(self.tools.len());
        let mut names = Vec::with_capacity(self.tools.len());
        for tool in self.tools {
            structs.push(self.expand_tool(tool));
            let const_ident = IdentName(&tool.name).const_ident();
            let name_lit = LitStr::new(&tool.name, Span::call_site());
            names.push(quote! { pub const #const_ident: &'static str = #name_lit; });
        }
        let vis = self.vis;
        quote! {
            #[allow(dead_code)]
            #vis mod tool_inputs {
                pub mod names {
                    #(#names)*
                }

                #(#structs)*
            }
        }
    }

    fn expand_tool(&self, tool: &ToolEntry) -> TokenStream {
        let ident = IdentName(&tool.name).type_ident();
        let name_lit = LitStr::new(&tool.name, Span::call_site());
        let merged = ToolSchemaMapper(&tool.input_schema).extract_fields();

        let struct_def = if merged.fields.is_empty() && merged.fallback_value {
            quote! {
                #[derive(::bevy_ecs::prelude::Component, Clone, Debug, ::serde::Deserialize)]
                pub struct #ident(pub ::serde_json::Value);
            }
        } else if merged.fields.is_empty() {
            quote! {
                #[derive(::bevy_ecs::prelude::Component, Clone, Copy, Debug, Default, PartialEq, Eq, ::serde::Deserialize)]
                #[serde(deny_unknown_fields)]
                pub struct #ident {}
            }
        } else {
            let mut fields = Vec::with_capacity(merged.fields.len());
            for (name, (schema, required)) in &merged.fields {
                let (field_ident, renamed) = IdentName(name).field_ident();
                let inner_ty = ToolSchemaType(schema).rust_type();
                let field_ty = if *required {
                    inner_ty
                } else {
                    quote! { ::core::option::Option<#inner_ty> }
                };
                let rename_attr = if renamed {
                    let lit = LitStr::new(name, Span::call_site());
                    quote! { #[serde(rename = #lit)] }
                } else {
                    quote! {}
                };
                fields.push(quote! { #rename_attr pub #field_ident: #field_ty });
            }
            let deny = if merged.allow_additional {
                quote! {}
            } else {
                quote! { #[serde(deny_unknown_fields)] }
            };
            quote! {
                #[derive(::bevy_ecs::prelude::Component, Clone, Debug, ::serde::Deserialize)]
                #deny
                pub struct #ident {
                    #(#fields,)*
                }
            }
        };

        quote! {
            #struct_def

            impl #ident {
                pub const NAME: &'static str = #name_lit;
            }
        }
    }
}

struct MergedFields {
    fields: BTreeMap<String, (ToolSchema, bool)>,
    allow_additional: bool,
    fallback_value: bool,
}

struct ToolSchemaMapper<'a>(&'a ToolSchema);

impl ToolSchemaMapper<'_> {
    fn extract_fields(&self) -> MergedFields {
        let schema = self.0;
        if !schema.properties.is_empty() {
            let required: BTreeSet<&str> = schema.required.iter().map(String::as_str).collect();
            let mut fields = BTreeMap::new();
            for (name, prop) in &schema.properties {
                fields.insert(
                    name.clone(),
                    (prop.clone(), required.contains(name.as_str())),
                );
            }
            return MergedFields {
                fields,
                allow_additional: schema.additional_properties,
                fallback_value: false,
            };
        }
        let branches = if !schema.one_of.is_empty() {
            &schema.one_of
        } else {
            &schema.any_of
        };
        if !branches.is_empty() {
            let mut fields: BTreeMap<String, (ToolSchema, usize)> = BTreeMap::new();
            let mut allow_additional = schema.additional_properties;
            let mut non_object = false;
            for branch in branches {
                allow_additional |= branch.additional_properties;
                if branch.properties.is_empty() {
                    non_object = true;
                    continue;
                }
                let branch_req: BTreeSet<&str> =
                    branch.required.iter().map(String::as_str).collect();
                for (name, prop) in &branch.properties {
                    let is_req = usize::from(branch_req.contains(name.as_str()));
                    fields
                        .entry(name.clone())
                        .and_modify(|(existing, count)| {
                            *count += is_req;
                            if !ToolSchemaType(existing).compatible_with(prop) {
                                *existing = ToolSchema::default();
                            }
                        })
                        .or_insert_with(|| (prop.clone(), is_req));
                }
            }
            if fields.is_empty() {
                return MergedFields {
                    fields: BTreeMap::new(),
                    allow_additional: true,
                    fallback_value: true,
                };
            }
            let branch_count = branches.len();
            let resolved = fields
                .into_iter()
                .map(|(name, (prop, req_count))| {
                    (name, (prop, !non_object && req_count == branch_count))
                })
                .collect();
            return MergedFields {
                fields: resolved,
                allow_additional,
                fallback_value: false,
            };
        }
        MergedFields {
            fields: BTreeMap::new(),
            allow_additional: schema.additional_properties,
            fallback_value: schema.additional_properties
                || !matches!(schema.schema_type, None | Some(SchemaKind::Object)),
        }
    }
}

struct ToolSchemaType<'a>(&'a ToolSchema);

impl ToolSchemaType<'_> {
    fn compatible_with(&self, other: &ToolSchema) -> bool {
        if self.0.schema_type != other.schema_type {
            return false;
        }
        match self.0.schema_type {
            Some(SchemaKind::Integer) => {
                self.0.minimum.is_some_and(|min| min >= 0)
                    == other.minimum.is_some_and(|min| min >= 0)
            }
            Some(SchemaKind::Array) => match (&self.0.items, &other.items) {
                (Some(a), Some(b)) => Self(a).compatible_with(b),
                (None, None) => true,
                _ => false,
            },
            _ => true,
        }
    }

    fn rust_type(&self) -> TokenStream {
        match self.0.schema_type {
            Some(SchemaKind::String) => quote! { ::std::string::String },
            Some(SchemaKind::Integer) => {
                if self.0.minimum.is_some_and(|min| min >= 0) {
                    quote! { u64 }
                } else {
                    quote! { i64 }
                }
            }
            Some(SchemaKind::Number) => quote! { f64 },
            Some(SchemaKind::Boolean) => quote! { bool },
            Some(SchemaKind::Array) => {
                let item_ty = match &self.0.items {
                    Some(item) => Self(item).rust_type(),
                    None => quote! { ::serde_json::Value },
                };
                quote! { ::std::vec::Vec<#item_ty> }
            }
            Some(SchemaKind::Object) | None => quote! { ::serde_json::Value },
        }
    }
}
