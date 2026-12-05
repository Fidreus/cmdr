//! Windows: `std`'s reader, whose `FindClose` answer is only `debug_assert`ed, so its drop never panics.

pub(crate) use super::std_reader::{RawEntry, Stream, remove_dir_all};
