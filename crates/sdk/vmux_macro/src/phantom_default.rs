use proc_macro2::TokenStream;
use quote::quote;
use syn::parse::{Parse, ParseStream};
use syn::{Data, DeriveInput, Fields, Ident, Index, Token, Type};

pub(crate) struct Declaration {
    item: DeriveInput,
    args: Arguments,
    fields: FieldLayout,
}

impl Declaration {
    pub(crate) fn parse(args: TokenStream, item: DeriveInput) -> syn::Result<Self> {
        let args = syn::parse2::<Arguments>(args)?;
        let fields = FieldLayout::parse(&item)?;
        Ok(Self { item, args, fields })
    }

    pub(crate) fn expand(&self) -> TokenStream {
        let item = &self.item;
        let name = &item.ident;
        let (impl_generics, ty_generics, where_clause) = item.generics.split_for_impl();
        let default_body = self.fields.default_body();
        let clone_copy = self.clone_copy_impls();
        quote! {
            #item

            impl #impl_generics ::core::default::Default for #name #ty_generics #where_clause {
                fn default() -> Self {
                    #default_body
                }
            }

            #clone_copy
        }
    }

    fn clone_copy_impls(&self) -> TokenStream {
        let name = &self.item.ident;
        let (impl_generics, ty_generics, where_clause) = self.item.generics.split_for_impl();
        if self.args.copy {
            return quote! {
                impl #impl_generics ::core::clone::Clone for #name #ty_generics #where_clause {
                    fn clone(&self) -> Self {
                        *self
                    }
                }

                impl #impl_generics ::core::marker::Copy for #name #ty_generics #where_clause {}
            };
        }
        if !self.args.clone {
            return TokenStream::new();
        }
        let clone_body = self.fields.clone_body();
        quote! {
            impl #impl_generics ::core::clone::Clone for #name #ty_generics #where_clause {
                fn clone(&self) -> Self {
                    #clone_body
                }
            }
        }
    }
}

enum FieldLayout {
    Named(Vec<(Ident, bool)>),
    Unnamed(Vec<bool>),
}

impl FieldLayout {
    fn parse(item: &DeriveInput) -> syn::Result<Self> {
        let Data::Struct(data) = &item.data else {
            return Err(syn::Error::new_spanned(
                item,
                "#[phantom_default] applies to a struct",
            ));
        };
        let (layout, has_phantom) = match &data.fields {
            Fields::Named(named) => {
                let mut entries = Vec::with_capacity(named.named.len());
                let mut found = false;
                for field in &named.named {
                    let ident = field
                        .ident
                        .clone()
                        .ok_or_else(|| syn::Error::new_spanned(field, "expected named field"))?;
                    let phantom = is_phantom_data(&field.ty);
                    found |= phantom;
                    entries.push((ident, phantom));
                }
                (Self::Named(entries), found)
            }
            Fields::Unnamed(unnamed) => {
                let mut entries = Vec::with_capacity(unnamed.unnamed.len());
                let mut found = false;
                for field in &unnamed.unnamed {
                    let phantom = is_phantom_data(&field.ty);
                    found |= phantom;
                    entries.push(phantom);
                }
                (Self::Unnamed(entries), found)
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
        Ok(layout)
    }

    fn default_body(&self) -> TokenStream {
        match self {
            Self::Named(entries) => {
                let inits = entries.iter().map(|(ident, phantom)| {
                    if *phantom {
                        quote!(#ident: ::core::marker::PhantomData)
                    } else {
                        quote!(#ident: ::core::default::Default::default())
                    }
                });
                quote!(Self { #(#inits,)* })
            }
            Self::Unnamed(entries) => {
                let inits = entries.iter().map(|phantom| {
                    if *phantom {
                        quote!(::core::marker::PhantomData)
                    } else {
                        quote!(::core::default::Default::default())
                    }
                });
                quote!(Self(#(#inits),*))
            }
        }
    }

    fn clone_body(&self) -> TokenStream {
        match self {
            Self::Named(entries) => {
                let inits = entries.iter().map(|(ident, phantom)| {
                    if *phantom {
                        quote!(#ident: ::core::marker::PhantomData)
                    } else {
                        quote!(#ident: ::core::clone::Clone::clone(&self.#ident))
                    }
                });
                quote!(Self { #(#inits,)* })
            }
            Self::Unnamed(entries) => {
                let inits = entries.iter().enumerate().map(|(index, phantom)| {
                    if *phantom {
                        quote!(::core::marker::PhantomData)
                    } else {
                        let slot = Index::from(index);
                        quote!(::core::clone::Clone::clone(&self.#slot))
                    }
                });
                quote!(Self(#(#inits),*))
            }
        }
    }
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
        let output = Declaration::parse(quote!(), item)
            .unwrap()
            .expand()
            .to_string();
        assert!(
            output.contains(
                "impl < Tag : Send + Sync + 'static > :: core :: default :: Default for DirtyPlugin < Tag >"
            )
        );
        assert!(output.contains("Self (:: core :: marker :: PhantomData)"));
        assert!(!output.contains("Clone"));
    }

    #[test]
    fn phantom_default_supports_named_fields_and_clone_copy() {
        let item: DeriveInput = parse_quote! {
            pub struct Index<I: Component, M: Component = I> {
                items: Vec<I>,
                marker: PhantomData<fn() -> M>,
            }
        };
        let output = Declaration::parse(quote!(clone), item)
            .unwrap()
            .expand()
            .to_string();
        assert!(output.contains("items : :: core :: default :: Default :: default ()"));
        assert!(output.contains("marker : :: core :: marker :: PhantomData"));
        assert!(output.contains("items : :: core :: clone :: Clone :: clone (& self . items)"));

        let copy_marker: DeriveInput = parse_quote! {
            pub struct Dirty<S: Send + Sync + 'static>(PhantomData<fn() -> S>);
        };
        let output = Declaration::parse(quote!(clone, copy), copy_marker)
            .unwrap()
            .expand()
            .to_string();
        assert!(output.contains(":: core :: marker :: Copy for Dirty < S >"));
        assert!(output.contains("* self"));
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
            assert!(Declaration::parse(args, item).is_err());
        }
    }
}
