pub mod code_actions;
pub mod completion;
pub mod definition;
pub mod diagnostics;
pub mod folding;
pub mod formatting;
pub mod hover;
pub mod inlay_hint;
pub mod modules;
pub mod rename;
mod server;
pub mod shared;
pub mod signature_help;
pub mod symbols;

pub use server::MpLanguageServer;
