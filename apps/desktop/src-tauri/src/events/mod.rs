//! The app's frontend event surface for subsystems that don't speak Tauri.
//!
//! A subsystem describes what happened as a typed value; a module here turns it
//! into the Tauri payload the frontend subscribes to. That keeps wire names,
//! payload shapes, and the words a human reads on this side of the boundary.
//!
//! - `drive_mapping`: ejects running, a watched folder gone, and a repository that moved on.
//! - `index_mapping`: the drive index, media index, and importance subsystems.
//! - `network_mapping`: hosts found and lost, the kernel-mount notice, and a volume's connection.
//! - `volume_mapping`: a storage backend's connection transitions.

pub mod drive_mapping;
pub mod index_mapping;
pub mod network_mapping;
pub mod volume_mapping;
