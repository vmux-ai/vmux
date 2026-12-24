#[doc(hidden)]
pub use definition::CommandMessageRegistration;
pub use definition::{
    BindCommands, CommandBinding, CommandBindingRegistration, CommandDefinition, CommandDispatch,
    CommandInvocation, CommandMcp, CommandMessage, CommandMessageBinding, CommandRuntimePlugin,
    CommandShortcut, DispatchCommandInvocations, ReadCommandRequests, WriteCommandBarSnapshots,
    WriteCommandRequests,
};
pub use descriptor::LocalizedCommandName;
pub use settings::ResolvedLocale;
pub use shortcut::{
    Binding, ChordLookup, ChordMatch, KeyCombo, KeyContext, Keymap, KeymapTable, KeymapView,
    Modifiers, ResolvedKey, Shortcut, Source, When,
};

pub(crate) mod definition;
pub(crate) mod descriptor;
pub(crate) mod settings;
pub(crate) mod shortcut;
