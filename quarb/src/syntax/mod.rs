//! The syntax layer: the language as text and tree, no execution.
//! One grammar parses the calculator and the graph language, so the
//! layer sits at the bottom and knows nothing above the value
//! literals it builds.
pub mod ast;
pub mod construct;
pub mod dotquai;
pub mod expand;
pub mod highlight;
pub mod lexer;
pub(crate) mod local_ordinal;
pub mod man;
pub(crate) mod metadata_step;
pub mod parser;
pub(crate) mod quantifiers;
pub mod registry;
pub mod signature;
pub mod unparse;
pub(crate) mod written_lists;
