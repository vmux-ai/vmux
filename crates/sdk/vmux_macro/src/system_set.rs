use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use syn::parse::{Parse, ParseStream};
use syn::{Data, DeriveInput, Fields, Ident, Token, Type};

pub(crate) struct Declaration {
    item: DeriveInput,
    typed_arity: Option<usize>,
}

impl TryFrom<(TokenStream, DeriveInput)> for Declaration {
    type Error = syn::Error;

    fn try_from((args, item): (TokenStream, DeriveInput)) -> syn::Result<Self> {
        let parsed = syn::parse2::<Arguments>(args)?;
        if matches!(item.data, Data::Union(_)) {
            return Err(syn::Error::new_spanned(
                &item,
                "#[system_set] applies to a struct or enum",
            ));
        }
        let typed_arity = if parsed.typed {
            if !item.generics.params.is_empty() {
                return Err(syn::Error::new_spanned(
                    &item.generics,
                    "#[system_set(typed)] cannot be used on a generic struct",
                ));
            }
            let Data::Struct(data) = &item.data else {
                return Err(syn::Error::new_spanned(
                    &item,
                    "#[system_set(typed)] requires a tuple struct of TypeId fields",
                ));
            };
            let Fields::Unnamed(fields) = &data.fields else {
                return Err(syn::Error::new_spanned(
                    &data.fields,
                    "#[system_set(typed)] requires a tuple struct of TypeId fields",
                ));
            };
            let arity = fields.unnamed.len();
            if !(1..=3).contains(&arity) {
                return Err(syn::Error::new_spanned(
                    fields,
                    "#[system_set(typed)] supports 1 to 3 TypeId fields",
                ));
            }
            for field in &fields.unnamed {
                if !is_type_id(&field.ty) {
                    return Err(syn::Error::new_spanned(
                        &field.ty,
                        "#[system_set(typed)] fields must have type TypeId",
                    ));
                }
            }
            Some(arity)
        } else {
            None
        };
        Ok(Self { item, typed_arity })
    }
}

impl From<Declaration> for TokenStream {
    fn from(declaration: Declaration) -> Self {
        let item = &declaration.item;
        let constructor = match declaration.typed_arity {
            Some(arity) => {
                let name = &item.ident;
                let params: Vec<Ident> = if arity == 1 {
                    vec![format_ident!("T")]
                } else {
                    (0..arity).map(|index| format_ident!("T{index}")).collect()
                };
                quote! {
                    impl #name {
                        pub fn of<
                            #(#params: ::core::marker::Send + ::core::marker::Sync + 'static),*
                        >() -> Self {
                            Self(#(::core::any::TypeId::of::<#params>()),*)
                        }
                    }
                }
            }
            None => TokenStream::new(),
        };
        quote! {
            #[derive(
                ::bevy_ecs::schedule::SystemSet,
                ::core::clone::Clone,
                ::core::marker::Copy,
                ::core::fmt::Debug,
                ::core::cmp::PartialEq,
                ::core::cmp::Eq,
                ::core::hash::Hash,
            )]
            #item
            #constructor
        }
    }
}

struct Arguments {
    typed: bool,
}

impl Parse for Arguments {
    fn parse(input: ParseStream) -> syn::Result<Self> {
        let mut typed = false;
        while !input.is_empty() {
            let ident: Ident = input.parse()?;
            if ident == "typed" {
                if typed {
                    return Err(syn::Error::new_spanned(ident, "duplicate `typed`"));
                }
                typed = true;
            } else {
                return Err(syn::Error::new_spanned(
                    ident,
                    "expected `typed` or empty arguments",
                ));
            }
            if input.peek(Token![,]) {
                input.parse::<Token![,]>()?;
            } else if !input.is_empty() {
                return Err(input.error("expected `,`"));
            }
        }
        Ok(Self { typed })
    }
}

fn is_type_id(ty: &Type) -> bool {
    let Type::Path(path) = ty else {
        return false;
    };
    path.qself.is_none()
        && path
            .path
            .segments
            .last()
            .is_some_and(|segment| segment.ident == "TypeId" && segment.arguments.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;
    use syn::parse_quote;

    #[test]
    fn system_set_expands_derives_for_structs_and_enums() {
        let unit: DeriveInput = parse_quote! {
            pub struct OrderSet;
        };
        let declaration = Declaration::try_from((quote!(), unit)).unwrap();
        let output = TokenStream::from(declaration).to_string();
        assert!(output.contains(":: bevy_ecs :: schedule :: SystemSet"));
        assert!(output.contains(":: core :: hash :: Hash"));
        assert!(!output.contains("pub fn of"));

        let phases: DeriveInput = parse_quote! {
            pub enum JobSet {
                Submit,
                Apply,
            }
        };
        let declaration = Declaration::try_from((quote!(), phases)).unwrap();
        let output = TokenStream::from(declaration).to_string();
        assert!(output.contains(":: bevy_ecs :: schedule :: SystemSet"));
        assert!(output.contains("pub enum JobSet"));
    }

    #[test]
    fn typed_system_set_generates_of_for_one_two_and_three_type_ids() {
        let one: DeriveInput = parse_quote! {
            pub struct TaskSet(TypeId);
        };
        let declaration = Declaration::try_from((quote!(typed), one)).unwrap();
        let output = TokenStream::from(declaration).to_string();
        assert!(output.contains("pub fn of < T : :: core :: marker :: Send"));
        assert!(output.contains(":: core :: any :: TypeId :: of :: < T > ()"));

        let two: DeriveInput = parse_quote! {
            pub struct IdentityIndexSet(std::any::TypeId, std::any::TypeId);
        };
        let declaration = Declaration::try_from((quote!(typed), two)).unwrap();
        let output = TokenStream::from(declaration).to_string();
        assert!(output.contains(":: core :: any :: TypeId :: of :: < T0 > ()"));
        assert!(output.contains(":: core :: any :: TypeId :: of :: < T1 > ()"));

        let three: DeriveInput = parse_quote! {
            pub struct ExternalIdentityIndexSet(TypeId, TypeId, TypeId);
        };
        let declaration = Declaration::try_from((quote!(typed), three)).unwrap();
        let output = TokenStream::from(declaration).to_string();
        assert!(output.contains(":: core :: any :: TypeId :: of :: < T2 > ()"));
    }

    #[test]
    fn system_set_rejects_invalid_targets_and_arguments() {
        let cases: Vec<(TokenStream, DeriveInput)> = vec![
            (
                quote!(unknown),
                parse_quote!(
                    struct BadSet;
                ),
            ),
            (
                quote!(typed, typed),
                parse_quote!(
                    struct BadSet(TypeId);
                ),
            ),
            (
                quote!(typed),
                parse_quote!(
                    struct BadSet;
                ),
            ),
            (
                quote!(typed),
                parse_quote!(
                    struct BadSet(u64);
                ),
            ),
            (
                quote!(typed),
                parse_quote!(
                    struct BadSet<T>(TypeId);
                ),
            ),
            (
                quote!(typed),
                parse_quote!(
                    struct BadSet(TypeId, TypeId, TypeId, TypeId);
                ),
            ),
            (
                quote!(typed),
                parse_quote!(
                    enum BadSet {
                        A,
                    }
                ),
            ),
        ];
        for (args, item) in cases {
            assert!(Declaration::try_from((args, item)).is_err());
        }
    }
}
