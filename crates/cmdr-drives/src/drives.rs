//! The drives, connected to an app.

use std::ops::Deref;
use std::sync::Arc;

use super::drive_release::DriveRelease;
use super::from_app::FromApp;

/// What the app answers, and the one gate every index stop and start of
/// a drive goes through. Cheap to clone, so a watcher or a background thread takes its own.
///
/// ❗ One per app: two would each have a gate of their own.
#[derive(Clone)]
pub struct Drives {
    app: Arc<FromApp>,
    gate: DriveRelease,
}

impl Drives {
    /// Over a gate that asks this same app. `connect` is what builds the two together.
    pub(crate) fn new(app: Arc<FromApp>, gate: DriveRelease) -> Self {
        Self { app, gate }
    }

    /// The gate every stop and every non-root start of a drive's index goes through.
    pub fn gate(&self) -> &DriveRelease {
        &self.gate
    }
}

impl Deref for Drives {
    type Target = FromApp;

    fn deref(&self) -> &FromApp {
        &self.app
    }
}
