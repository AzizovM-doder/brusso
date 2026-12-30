//! Parser and serializer for Bruno's plain-text `.bru` format.
//!
//! The parsed [`Document`] keeps every block in file order, including blocks
//! Brusso does not interpret yet (scripts, tests, docs, unknown names), so that
//! saving a file never drops data. To save over an existing file use
//! [`Document::update`], which also keeps the layout of unchanged blocks.
//!
//! ```
//! let source = "get {\n  url: https://example.com\n}\n";
//! let doc = brusso_bru::parse(source).unwrap();
//! assert_eq!(doc.method().as_deref(), Some("GET"));
//! assert_eq!(doc.to_bru().unwrap(), source);
//! ```

mod ast;
mod parser;
mod serializer;
mod update;
mod view;

pub use ast::{Block, Content, Document, Entry, Item, ListItem, Node, Value};
pub use parser::{parse, ParseError};
pub use serializer::SerializeError;
pub use update::UpdateError;
pub use view::{Environment, KeyValue, MultipartField, PartValue, Settings};
