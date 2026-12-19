//! The read tools: what's at a place, by path.
//!
//! - `about_item`: what one file or folder is, where it came from, what owns it, what removing
//!   it would mean.

mod about;

pub(crate) use about::AboutItemRequest;
pub use about::about_item;
