use proc_macro2::TokenStream;
use quote::{ToTokens, quote};
use syn::parse::{Parse, ParseStream};
use syn::{Data, DeriveInput, Fields, Ident, Index, Token, Type, WhereClause, parse_quote};

pub(crate) struct Declaration {
    item: DeriveInput,
    args: Arguments,
    fields: FieldLayout,
}

impl TryFrom<(TokenStream, DeriveInput)> for Declaration {
    type Error = syn::Error;

    fn try_from((args, item): (TokenStream, DeriveInput)) -> syn::Result<Self> {
        let args = syn::parse2::<Arguments>(args)?;
        let fields = FieldLayout::try_from(&item)?;
        Ok(Self { item, args, fields })
    }
}

impl From<Declaration> for TokenStream {
    fn from(declaration: Declaration) -> Self {
        let item = &declaration.item;
        let name = &item.ident;
        let (impl_generics, ty_generics, _) = item.generics.split_for_impl();
        let default_where = where_with_bounds(
            &item.generics.where_clause,
            &declaration.fields.non_phantom,
            quote!(::core::default::Default),
        );
        let (default_body, clone_body) =
            <(TokenStream, TokenStream)>::from(&declaration.fields.kind);
        let clone_copy = if declaration.args.copy {
            let copy_where = where_with_bounds(
                &item.generics.where_clause,
                &declaration.fields.non_phantom,
                quote!(::core::marker::Copy),
            );
            quote! {
                impl #impl_generics ::core::clone::Clone for #name #ty_generics #copy_where {
                    fn clone(&self) -> Self {
                        *self
                    }
                }

                impl #impl_generics ::core::marker::Copy for #name #ty_generics #copy_where {}
            }
        } else if declaration.args.clone {
            let clone_where = where_with_bounds(
                &item.generics.where_clause,
                &declaration.fields.non_phantom,
                quote!(::core::clone::Clone),
            );
            quote! {
                impl #impl_generics ::core::clone::Clone for #name #ty_generics #clone_where {
                    fn clone(&self) -> Self {
                        #clone_body
                    }
                }
            }
        } else {
            TokenStream::new()
        };
        quote! {
            #item

            impl #impl_generics ::core::default::Default for #name #ty_generics #default_where {
                fn default() -> Self {
                    #default_body
                }
            }

            #clone_copy
        }
    }
}

struct FieldLayout {
    kind: FieldKind,
    non_phantom: Vec<Type>,
}

enum FieldKind {
    Named(Vec<(Ident, bool)>),
    Unnamed(Vec<bool>),
}

impl TryFrom<&DeriveInput> for FieldLayout {
    type Error = syn::Error;

    fn try_from(item: &DeriveInput) -> syn::Result<Self> {
        let Data::Struct(data) = &item.data else {
            return Err(syn::Error::new_spanned(
                item,
                "#[phantom_default] applies to a struct",
            ));
        };
        let mut non_phantom = Vec::new();
        let mut has_phantom = false;
        let kind = match &data.fields {
            Fields::Named(named) => {
                let mut entries = Vec::with_capacity(named.named.len());
                for field in &named.named {
                    let ident = field
                        .ident
                        .clone()
                        .ok_or_else(|| syn::Error::new_spanned(field, "expected named field"))?;
                    let phantom = is_phantom_data(&field.ty);
                    has_phantom |= phantom;
                    if !phantom {
                        non_phantom.push(field.ty.clone());
                    }
                    entries.push((ident, phantom));
                }
                FieldKind::Named(entries)
            }
            Fields::Unnamed(unnamed) => {
                let mut entries = Vec::with_capacity(unnamed.unnamed.len());
                for field in &unnamed.unnamed {
                    let phantom = is_phantom_data(&field.ty);
                    has_phantom |= phantom;
                    if !phantom {
                        non_phantom.push(field.ty.clone());
                    }
                    entries.push(phantom);
                }
                FieldKind::Unnamed(entries)
            }
            Fields::Unit => {
                return Err(syn::Error::new_spanned(
                    item,
                    "#[phantom_default] requires at least one PhantomData field",
                ));
            }
        };
        if !has_phantom {
            return Err(syn::Error::new_spanned(
                item,
                "#[phantom_default] requires at least one PhantomData field",
            ));
        }
        Ok(Self { kind, non_phantom })
    }
}

impl From<&FieldKind> for (TokenStream, TokenStream) {
    fn from(kind: &FieldKind) -> Self {
        match kind {
            FieldKind::Named(entries) => {
                let default_inits = entries.iter().map(|(ident, phantom)| {
                    if *phantom {
                        quote!(#ident: ::core::marker::PhantomData)
                    } else {
                        quote!(#ident: ::core::default::Default::default())
                    }
                });
                let clone_inits = entries.iter().map(|(ident, phantom)| {
                    if *phantom {
                        quote!(#ident: ::core::marker::PhantomData)
                    } else {
                        quote!(#ident: ::core::clone::Clone::clone(&self.#ident))
                    }
                });
                (
                    quote!(Self { #(#default_inits,)* }),
                    quote!(Self { #(#clone_inits,)* }),
                )
            }
            FieldKind::Unnamed(entries) => {
                let default_inits = entries.iter().map(|phantom| {
                    if *phantom {
                        quote!(::core::marker::PhantomData)
                    } else {
                        quote!(::core::default::Default::default())
                    }
                });
                let clone_inits = entries.iter().enumerate().map(|(index, phantom)| {
                    if *phantom {
                        quote!(::core::marker::PhantomData)
                    } else {
                        let slot = Index::from(index);
                        quote!(::core::clone::Clone::clone(&self.#slot))
                    }
                });
                (
                    quote!(Self(#(#default_inits),*)),
                    quote!(Self(#(#clone_inits),*)),
                )
            }
        }
    }
}

fn where_with_bounds(
    base: &Option<WhereClause>,
    field_types: &[Type],
    bound: TokenStream,
) -> Option<WhereClause> {
    if field_types.is_empty() {
        return base.clone();
    }
    let mut clause = base.clone().unwrap_or_else(|| parse_quote!(where));
    let mut seen = Vec::new();
    for ty in field_types {
        let key = ty.to_token_stream().to_string();
        if seen.contains(&key) {
            continue;
        }
        seen.push(key);
        clause.predicates.push(parse_quote!(#ty: #bound));
    }
    Some(clause)
}

#[derive(Default)]
struct Arguments {
    clone: bool,
    copy: bool,
}

impl Parse for Arguments {
    fn parse(input: ParseStream) -> syn::Result<Self> {
        let mut args = Self::default();
        while !input.is_empty() {
            let ident: Ident = input.parse()?;
            match ident.to_string().as_str() {
                "clone" => {
                    if args.clone {
                        return Err(syn::Error::new_spanned(ident, "duplicate `clone`"));
                    }
                    args.clone = true;
                }
                "copy" => {
                    if args.copy {
                        return Err(syn::Error::new_spanned(ident, "duplicate `copy`"));
                    }
                    args.copy = true;
                }
                _ => {
                    return Err(syn::Error::new_spanned(ident, "expected `clone` or `copy`"));
                }
            }
            if input.peek(Token![,]) {
                input.parse::<Token![,]>()?;
            } else if !input.is_empty() {
                return Err(input.error("expected `,`"));
            }
        }
        Ok(args)
    }
}

fn is_phantom_data(ty: &Type) -> bool {
    let Type::Path(path) = ty else {
        return false;
    };
    path.qself.is_none()
        && path
            .path
            .segments
            .last()
            .is_some_and(|segment| segment.ident == "PhantomData")
}

#[cfg(test)]
mod tests {
    use super::*;
    use syn::parse_quote;

    #[test]
    fn phantom_default_generates_default_without_extra_bounds() {
        let item: DeriveInput = parse_quote! {
            pub struct DirtyPlugin<Tag: Send + Sync + 'static = ()>(PhantomData<fn() -> Tag>);
        };
        let declaration = Declaration::try_from((quote!(), item)).unwrap();
        let output = TokenStream::from(declaration).to_string();
        assert!(output.contains(
            "impl < Tag : Send + Sync + 'static > :: core :: default :: Default for DirtyPlugin < Tag >"
        ));
        assert!(output.contains("Self (:: core :: marker :: PhantomData)"));
        assert!(!output.contains("where"));
        assert!(!output.contains("Clone"));
    }

    #[test]
    fn phantom_default_bounds_only_non_phantom_fields_and_preserves_existing_where() {
        let item: DeriveInput = parse_quote! {
            pub struct Index<I, M>
            where
                I: Send,
            {
                items: Vec<I>,
                marker: PhantomData<fn() -> M>,
            }
        };
        let declaration = Declaration::try_from((quote!(clone), item)).unwrap();
        let output = TokenStream::from(declaration).to_string();
        assert!(output.contains("where I : Send , Vec < I > : :: core :: default :: Default"));
        assert!(output.contains("where I : Send , Vec < I > : :: core :: clone :: Clone"));
        assert!(!output.contains("M :"));
        assert!(output.contains("items : :: core :: default :: Default :: default ()"));
        assert!(output.contains("marker : :: core :: marker :: PhantomData"));
        assert!(output.contains("items : :: core :: clone :: Clone :: clone (& self . items)"));

        let copy_marker: DeriveInput = parse_quote! {
            pub struct Dirty<S: Send + Sync + 'static>(PhantomData<fn() -> S>);
        };
        let declaration = Declaration::try_from((quote!(clone, copy), copy_marker)).unwrap();
        let output = TokenStream::from(declaration).to_string();
        assert!(output.contains(":: core :: marker :: Copy for Dirty < S >"));
        assert!(!output.contains("where"));
        assert!(output.contains("* self"));

        let mixed_copy: DeriveInput = parse_quote! {
            pub struct Pair<A, B> {
                value: A,
                marker: PhantomData<fn() -> B>,
            }
        };
        let declaration = Declaration::try_from((quote!(copy), mixed_copy)).unwrap();
        let output = TokenStream::from(declaration).to_string();
        assert!(output.contains("where A : :: core :: default :: Default"));
        assert!(output.contains("where A : :: core :: marker :: Copy"));
        assert!(!output.contains("B :"));
    }

    #[test]
    fn phantom_default_rejects_invalid_inputs() {
        let cases: Vec<(TokenStream, DeriveInput)> = vec![
            (
                quote!(),
                parse_quote!(
                    struct NoFields;
                ),
            ),
            (
                quote!(),
                parse_quote!(
                    struct Plain(u32);
                ),
            ),
            (
                quote!(),
                parse_quote!(
                    enum Bad<T> {
                        A(PhantomData<T>),
                    }
                ),
            ),
            (
                quote!(debug),
                parse_quote!(
                    struct Bad<T>(PhantomData<fn() -> T>);
                ),
            ),
            (
                quote!(copy, copy),
                parse_quote!(
                    struct Bad<T>(PhantomData<fn() -> T>);
                ),
            ),
        ];
        for (args, item) in cases {
            assert!(Declaration::try_from((args, item)).is_err());
        }
    }
}
