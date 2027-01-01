use proc_macro2::TokenStream;
use quote::quote;
use syn::{DeriveInput, parse_quote};

use expand::{
    expand_direct_mapping, expand_field_mapping, expand_single_message, expand_unit_binding,
    reject_decode_or_owner,
};
use parse::{Args, CommandKind};

mod expand;
mod parse;

pub(crate) fn expand(args: TokenStream, input: DeriveInput) -> syn::Result<TokenStream> {
    let args = syn::parse2::<Args>(args)?;
    reject_decode_or_owner(&args, &input.ident)?;
    let ident = &input.ident;
    let owner = args
        .owner
        .clone()
        .unwrap_or_else(|| parse_quote!(crate::Feature));
    match args.kind {
        CommandKind::ManualMessage => {
            if !input.generics.params.is_empty() {
                return Err(syn::Error::new_spanned(
                    &input.generics,
                    "command messages cannot be generic",
                ));
            }
            Ok(quote! {
                #input

                impl #ident {
                    pub const COMMAND_MESSAGE: ::vmux_manifest::command::CommandMessageRegistration =
                        ::vmux_manifest::command::CommandMessageRegistration {
                            type_id: ::core::any::TypeId::of::<#ident>,
                            owner: || ::vmux_manifest::manifest::FeatureId(::core::any::TypeId::of::<#owner>()),
                            ids: ::core::option::Option::None,
                            attach: |entity, definition, commands| {
                                let invocation = ::vmux_manifest::command::CommandInvocation::from((
                                    ::vmux_manifest::command::__private::Entity::PLACEHOLDER,
                                    definition.id.as_str(),
                                ));
                                if <#ident as ::core::convert::TryFrom<
                                    &::vmux_manifest::command::CommandInvocation,
                                >>::try_from(&invocation)
                                .is_ok()
                                {
                                    commands.entity(entity).insert(
                                        ::vmux_manifest::command::CommandMessageBinding::<#ident>::default(),
                                    );
                                }
                            },
                        };
                }
            })
        }
        CommandKind::ManualBinding => {
            if !input.generics.params.is_empty() {
                return Err(syn::Error::new_spanned(
                    &input.generics,
                    "command bindings cannot be generic",
                ));
            }
            Ok(quote! {
                #input

                impl #ident {
                    pub const COMMAND_BINDING: ::vmux_manifest::command::CommandBindingRegistration =
                        ::vmux_manifest::command::CommandBindingRegistration {
                            type_id: ::core::any::TypeId::of::<#ident>,
                            feature: ::vmux_manifest::CommandBindingRegistration {
                                owner: || ::vmux_manifest::manifest::FeatureId(::core::any::TypeId::of::<#owner>()),
                                source: #owner::MANIFEST.source,
                                cache: #owner::MANIFEST.cache,
                                selector: ::core::option::Option::None,
                            },
                            attach: |entity, definition, commands| {
                                if let ::core::result::Result::Ok(bundle) =
                                    <#ident as ::core::convert::TryFrom<&str>>::try_from(
                                        definition.id.as_str(),
                                    )
                                {
                                    commands.entity(entity).insert(bundle);
                                }
                            },
                        };
                }
            })
        }
        CommandKind::UnitBinding => expand_unit_binding(args, input, owner),
        CommandKind::SingleMessage => expand_single_message(args, input, owner),
        CommandKind::DirectMapping => expand_direct_mapping(args, input, owner),
        CommandKind::FieldMapping => expand_field_mapping(args, input, owner),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use quote::quote;
    use syn::parse_quote;

    #[test]
    fn expands_single_unit_command_message() {
        let input: DeriveInput = parse_quote! {
            pub struct CloseRequest;
        };
        let output = expand(quote!("close_pane"), input).unwrap().to_string();

        assert!(output.contains(
            "TryFrom < & :: vmux_manifest :: command :: CommandInvocation > for CloseRequest"
        ));
        assert!(output.contains("invocation . id != \"close_pane\""));
        assert!(output.contains("pub const COMMAND_MESSAGE : :: vmux_manifest :: command :: CommandMessageRegistration = :: vmux_manifest :: command :: CommandMessageRegistration {"));
        assert!(output.contains("ids : :: core :: option :: Option :: Some (& [\"close_pane\"])"));
        assert!(!output.contains("inventory"));
    }

    #[test]
    fn expands_argument_and_caller_and_value_fields_and_strips_field_attrs() {
        let input: DeriveInput = parse_quote! {
            pub struct OpenRequest {
                #[command(caller)]
                origin: Entity,
                pub url: Option<String>,
                pub count: u32,
                #[command(default = PaneTarget::NewSplit)]
                pub target: PaneTarget,
                #[command(value = OpenPolicy::ReplaceStartup)]
                pub policy: OpenPolicy,
            }
        };
        let output = expand(quote!("open_in_place"), input).unwrap().to_string();

        assert!(!output.contains("# [command"));
        assert!(output.contains("origin : invocation . caller"));
        assert!(output.contains(
            "url : invocation . arguments . 0 . get (\"url\") . and_then (| value | :: vmux_manifest :: command :: __private :: serde_json :: from_value (value . clone ()) . ok ()) ,"
        ));
        assert!(output.contains(
            "count : invocation . arguments . 0 . get (\"count\") . and_then (| value | :: vmux_manifest :: command :: __private :: serde_json :: from_value (value . clone ()) . ok ()) . ok_or (()) ?"
        ));
        assert!(output.contains(
            "target : invocation . arguments . 0 . get (\"target\") . and_then (| value | :: vmux_manifest :: command :: __private :: serde_json :: from_value (value . clone ()) . ok ()) . unwrap_or_else (|| PaneTarget :: NewSplit)"
        ));
        assert!(output.contains("policy : OpenPolicy :: ReplaceStartup"));
    }

    #[test]
    fn expands_direct_multi_id_mapping_with_literals_and_paths() {
        let input: DeriveInput = parse_quote! {
            struct OpenStatusPickerRequest(CommandBarPicker);
        };
        let output = expand(
            quote!(
                EditorPicker::ENCODING => Self(CommandBarPicker::new(EditorPicker::ENCODING)),
                "browser_open_goto_line" => Self(CommandBarPicker::new("browser_open_goto_line")),
            ),
            input,
        )
        .unwrap()
        .to_string();

        assert!(output.contains("match invocation . id . as_str ()"));
        assert!(output.contains("EditorPicker :: ENCODING => :: core :: result :: Result :: Ok"));
        assert!(output.contains("\"browser_open_goto_line\" => :: core :: result :: Result :: Ok"));
        assert!(output.contains("ids : :: core :: option :: Option :: Some (& [EditorPicker :: ENCODING , \"browser_open_goto_line\"])"));
    }

    #[test]
    fn expands_field_mapping_with_caller_and_defaults() {
        let input: DeriveInput = parse_quote! {
            pub struct NavigationRequest {
                #[command(value = NavigationTargetKind::Origin)]
                target_kind: NavigationTargetKind,
                #[command(caller)]
                target: Entity,
                operation: NavigationOperation,
            }
        };
        let output = expand(
            quote!(
                operation = {
                    "browser_prev_page" => NavigationOperation::Back,
                    "browser_reload" => NavigationOperation::Reload,
                }
            ),
            input,
        )
        .unwrap()
        .to_string();

        assert!(output.contains("let operation = match invocation . id . as_str ()"));
        assert!(output.contains("\"browser_prev_page\" => NavigationOperation :: Back"));
        assert!(output.contains("target_kind : NavigationTargetKind :: Origin"));
        assert!(output.contains("target : invocation . caller"));
        assert!(output.contains("ids : :: core :: option :: Option :: Some (& [\"browser_prev_page\" , \"browser_reload\"])"));
    }

    #[test]
    fn decode_mode_skips_command_message_registration() {
        let input: DeriveInput = parse_quote! {
            struct TuiQuitRequest;
        };
        let output = expand(quote!(decode, "quit"), input).unwrap().to_string();

        assert!(output.contains(
            "TryFrom < & :: vmux_manifest :: command :: CommandInvocation > for TuiQuitRequest"
        ));
        assert!(!output.contains("COMMAND_MESSAGE"));
        assert!(!output.contains("inventory"));
    }

    #[test]
    fn rejects_missing_mapped_field_and_invalid_decode_combinations() {
        let input: DeriveInput = parse_quote! {
            struct Sample {
                other: u32,
            }
        };
        assert!(expand(quote!(direction = { "a" => 1 }), input).is_err());

        let unit: DeriveInput = parse_quote! {
            struct Sample;
        };
        assert!(expand(quote!(decode, owner = crate::Feature, "a"), unit.clone()).is_err());
        assert!(expand(quote!(decode), unit).is_err());
    }

    #[test]
    fn binding_macros_emit_command_binding_registration_without_custom_traits_or_inventory() {
        let unit: DeriveInput = parse_quote! {
            struct OpenSettingsBinding;
        };
        let unit_output = expand(quote!(), unit).unwrap().to_string();
        assert!(unit_output.contains(
            "pub const COMMAND_BINDING : :: vmux_manifest :: command :: CommandBindingRegistration"
        ));
        assert!(unit_output.contains("TryFrom < & str > for OpenSettingsBinding"));
        assert!(!unit_output.contains("FeatureCommandBinding"));
        assert!(!unit_output.contains("CommandBinding for"));
        assert!(!unit_output.contains("inventory"));

        let manual: DeriveInput = parse_quote! {
            struct ChoiceBinding(u32);
        };
        let manual_output = expand(quote!(binding), manual).unwrap().to_string();
        assert!(manual_output.contains(
            "pub const COMMAND_BINDING : :: vmux_manifest :: command :: CommandBindingRegistration"
        ));
        assert!(!manual_output.contains("FeatureCommandBinding"));
        assert!(!manual_output.contains("inventory"));
    }
}
