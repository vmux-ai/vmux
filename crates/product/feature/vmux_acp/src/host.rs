pub use plugin::AcpPlugin;

mod plugin;

mod acp;
mod approval;
mod attach;
mod attachment;
mod attention;
mod attention_context;
mod command;
mod command_bar;
mod continuation;
mod event;
pub(crate) mod external;
mod follow;
mod follow_layout;
mod handoff;
mod ingress;
mod model_selection;
mod navigation;
mod page_opener;
mod plan;
mod prompt_workspace;
mod runtime;
mod toast;

#[cfg(test)]
mod test_support;

mod tidy;
