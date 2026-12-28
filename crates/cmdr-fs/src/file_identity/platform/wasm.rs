//! The browser build has no local disk, so no metadata ever describes a real node.

use std::fs::Metadata;
use std::path::Path;

use super::super::{DeviceId, FileId, Follow};

pub(crate) fn file_id(_metadata: &Metadata) -> Option<FileId> {
    None
}

pub(crate) fn file_id_at(_path: &Path, _follow: Follow) -> std::io::Result<Option<FileId>> {
    Ok(None)
}

pub(crate) fn file_id_of_lstat(_metadata: &Metadata, _path: &Path) -> Option<FileId> {
    None
}

pub(crate) fn file_id_of_open(_file: &std::fs::File) -> Option<FileId> {
    None
}

pub(crate) fn device_of(_metadata: &Metadata) -> Option<DeviceId> {
    None
}

pub(crate) fn device_of_open(_file: &std::fs::File) -> Option<DeviceId> {
    None
}

pub(crate) fn device_at(_path: &Path) -> Option<DeviceId> {
    None
}

pub(crate) fn link_count(_metadata: &Metadata) -> Option<u64> {
    None
}

pub(crate) fn read_node(path: &Path, follow: Follow) -> std::io::Result<super::super::NodeParts> {
    let metadata = match follow {
        Follow::Links => std::fs::metadata(path)?,
        Follow::NotLinks => std::fs::symlink_metadata(path)?,
    };
    Ok((metadata, None, None))
}

pub(crate) fn recorded_nanos_at(_path: &Path, _metadata: &Metadata) -> Option<i128> {
    None
}

pub(crate) fn recorded_nanos_of_open(_file: &std::fs::File, _metadata: &Metadata) -> Option<i128> {
    None
}
