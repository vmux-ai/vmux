#[doc(hidden)]
pub use definition::CommandMessageRegistration;
pub use definition::{
    BindCommands, CommandBinding, CommandBindingRegistration, CommandDefinition, CommandDispatch,
    CommandInvocation, CommandMcp, CommandMessage, CommandRuntimePlugin, CommandShortcut,
    DispatchCommandInvocations, ReadCommandRequests, WriteCommandBarSnapshots,
    WriteCommandRequests,
};
pub use settings::ResolvedLocale;
pub use shortcut::{
    Binding, ChordLookup, ChordMatch, KeyCombo, KeyContext, Keymap, KeymapMut, KeymapOps,
    Modifiers, ResolvedKey, Shortcut, Source, When,
};

pub use descriptor::{CommandArguments, CommandDefinitionOps, CommandGroupId, CommandShortcutsOps};

pub(crate) mod definition;
pub(crate) mod descriptor;
pub(crate) mod settings;
pub(crate) mod shortcut;
