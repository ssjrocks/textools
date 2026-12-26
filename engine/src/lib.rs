//! Textools engine: text tools that work the same on a few words and on a terabyte.

pub mod ctx;
pub mod diff;
pub mod doc;
pub mod encoding;
pub mod ext;
pub mod find;
pub mod order;
pub mod pipe;
pub mod save;
pub mod store;
pub mod sys;
pub mod tools;
pub mod tree;

pub use ctx::{Config, Ctx, Error, Result};
pub use tree::Tree;
