use proc_macro2::TokenStream;
use quote::quote;
use syn::parse::{Parse, ParseStream};
use syn::{Data, DeriveInput, Ident, LitStr, Token};

pub(crate) struct Declaration {
    item: DeriveInput,
    args: Arguments,
}

impl Declaration {
    pub(crate) fn parse(args: TokenStream, item: DeriveInput) -> syn::Result<Self> {
        if matches!(item.data, Data::Union(_)) {
            return Err(syn::Error::new_spanned(
                &item,
                "#[component] applies to a struct or enum",
            ));
        }
        let args = syn::parse2::<Arguments>(args)?;
        Ok(Self { item, args })
    }

    pub(crate) fn expand(&self) -> TokenStream {
        let item = &self.item;
        let derives = self.derives();
        let reflect_attr = self.reflect_attr();
        let type_path_attr = match &self.args.reflect {
            Some(ReflectMode::Path(path)) => quote!(#[type_path = #path]),
            _ => TokenStream::new(),
        };
        let immutable_attr = if self.args.immutable {
            quote!(#[component(immutable)])
        } else {
            TokenStream::new()
        };
        quote! {
            #[derive(#(#derives),*)]
            #immutable_attr
            #reflect_attr
            #type_path_attr
            #item
        }
    }

    fn derives(&self) -> Vec<TokenStream> {
        let mut list = vec![quote!(::bevy_ecs::component::Component)];
        if !self.args.no_clone {
            list.push(quote!(::core::clone::Clone));
        }
        if self.args.copy {
            list.push(quote!(::core::marker::Copy));
        }
        if !self.args.no_debug {
            list.push(quote!(::core::fmt::Debug));
        }
        if self.args.default {
            list.push(quote!(::core::default::Default));
        }
        if !self.args.no_partial_eq {
            list.push(quote!(::core::cmp::PartialEq));
        }
        if !self.args.no_eq && !self.args.no_partial_eq {
            list.push(quote!(::core::cmp::Eq));
        }
        if self.args.ord {
            list.push(quote!(::core::cmp::PartialOrd));
            list.push(quote!(::core::cmp::Ord));
        }
        if self.args.hash {
            list.push(quote!(::core::hash::Hash));
        }
        if self.args.reflect.is_some() {
            list.push(quote!(::bevy_reflect::Reflect));
        }
        list
    }

    fn reflect_attr(&self) -> TokenStream {
        if self.args.reflect.is_none() {
            return TokenStream::new();
        }
        if self.args.default {
            quote!(#[reflect(Component, Default)])
        } else {
            quote!(#[reflect(Component)])
        }
    }
}

enum ReflectMode {
    Default,
    Path(LitStr),
}

#[derive(Default)]
struct Arguments {
    reflect: Option<ReflectMode>,
    default: bool,
    copy: bool,
    hash: bool,
    ord: bool,
    immutable: bool,
    no_clone: bool,
    no_debug: bool,
    no_partial_eq: bool,
    no_eq: bool,
}

impl Arguments {
    fn parse_entry(&mut self, input: ParseStream) -> syn::Result<()> {
        let key: Ident = input.parse()?;
        match key.to_string().as_str() {
            "reflect" => {
                if self.reflect.is_some() {
                    return Err(syn::Error::new_spanned(key, "duplicate `reflect`"));
                }
                if input.peek(Token![=]) {
                    input.parse::<Token![=]>()?;
                    let path: LitStr = input.parse()?;
                    if path.value().is_empty() {
                        return Err(syn::Error::new_spanned(path, "type_path cannot be empty"));
                    }
                    self.reflect = Some(ReflectMode::Path(path));
                } else {
                    self.reflect = Some(ReflectMode::Default);
                }
            }
            "default" => set_flag(&mut self.default, &key)?,
            "copy" => set_flag(&mut self.copy, &key)?,
            "hash" => set_flag(&mut self.hash, &key)?,
            "ord" => set_flag(&mut self.ord, &key)?,
            "immutable" => set_flag(&mut self.immutable, &key)?,
            "no_clone" => set_flag(&mut self.no_clone, &key)?,
            "no_debug" => set_flag(&mut self.no_debug, &key)?,
            "no_partial_eq" => set_flag(&mut self.no_partial_eq, &key)?,
            "no_eq" => set_flag(&mut self.no_eq, &key)?,
            "clone" | "debug" | "partial_eq" | "eq" => {}
            _ => {
                return Err(syn::Error::new_spanned(
                    key,
                    "expected `reflect`, `default`, `copy`, `hash`, `ord`, `immutable`, `no_clone`, `no_debug`, `no_partial_eq`, or `no_eq`",
                ));
            }
        }
        Ok(())
    }
}

fn set_flag(slot: &mut bool, key: &Ident) -> syn::Result<()> {
    if *slot {
        return Err(syn::Error::new_spanned(key, format!("duplicate `{key}`")));
    }
    *slot = true;
    Ok(())
}

impl Parse for Arguments {
    fn parse(input: ParseStream) -> syn::Result<Self> {
        let mut args = Self::default();
        while !input.is_empty() {
            args.parse_entry(input)?;
            if input.peek(Token![,]) {
                input.parse::<Token![,]>()?;
            } else if !input.is_empty() {
                return Err(input.error("expected `,`"));
            }
        }
        if args.copy && args.no_clone {
            return Err(input.error("`copy` cannot be combined with `no_clone`"));
        }
        Ok(args)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use syn::parse_quote;

    #[test]
    fn component_expands_reflect_type_path_and_derives() {
        let item: DeriveInput = parse_quote! {
            pub struct Active;
        };
        let output = Declaration::parse(quote!(reflect = "vmux_ecs", default, copy), item)
            .unwrap()
            .expand()
            .to_string();
        assert!(output.contains(":: bevy_ecs :: component :: Component"));
        assert!(output.contains(":: core :: marker :: Copy"));
        assert!(output.contains(":: core :: default :: Default"));
        assert!(output.contains(":: bevy_reflect :: Reflect"));
        assert!(output.contains("# [reflect (Component , Default)]"));
        assert!(output.contains("# [type_path = \"vmux_ecs\"]"));
    }

    #[test]
    fn component_supports_non_default_reflect_and_opt_outs() {
        let item: DeriveInput = parse_quote! {
            pub struct Score(pub f32);
        };
        let output = Declaration::parse(quote!(reflect = "vmux_ecs", copy, no_eq), item)
            .unwrap()
            .expand()
            .to_string();
        assert!(output.contains("# [reflect (Component)]"));
        assert!(output.contains(":: core :: cmp :: PartialEq"));
        assert!(!output.contains(":: core :: cmp :: Eq"));
    }

    #[test]
    fn component_rejects_invalid_arguments() {
        let cases: Vec<(TokenStream, DeriveInput)> = vec![
            (
                quote!(reflect = ""),
                parse_quote!(
                    pub struct Bad;
                ),
            ),
            (
                quote!(unknown),
                parse_quote!(
                    pub struct Bad;
                ),
            ),
            (
                quote!(copy, copy),
                parse_quote!(
                    pub struct Bad;
                ),
            ),
            (
                quote!(copy, no_clone),
                parse_quote!(
                    pub struct Bad;
                ),
            ),
        ];
        for (args, item) in cases {
            assert!(Declaration::parse(args, item).is_err());
        }
    }
}
