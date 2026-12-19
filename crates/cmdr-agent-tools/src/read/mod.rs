//! The path-addressed reads: a place in, typed facts and honest coverage out.

pub(crate) mod listing;

pub(crate) use listing::{ListDirRefusal, list_dir_schema};
pub use listing::{human_size, list_dir};
