//! Values to and from text: displaying values and types, parsing user
//! input, UUIDs, nested values as trees of nodes, and the clipboard format.

pub mod clipboard;
pub mod display;
pub mod node;
mod parse;
pub(crate) mod uuid;

pub use parse::*;
pub use uuid::parse_field_value;
