//! Windows: nothing. A pipe's name is a hash, short whatever the data dir (`pipe_name`).

use std::path::PathBuf;

use crate::address::NoPlace;

pub(crate) fn short_home() -> Result<Option<PathBuf>, NoPlace> {
    Ok(None)
}
