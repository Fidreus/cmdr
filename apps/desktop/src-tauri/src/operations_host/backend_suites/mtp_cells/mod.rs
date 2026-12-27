//! Cells against a virtual MTP device, one gate for them all (`../mod.rs`).

/// "A copy keeps the source's date" onto and off a virtual MTP device.
mod mtp_dates_test;
/// Each item under its own name, onto and within a virtual MTP device, then undone.
mod mtp_named_leaves_test;
/// A phone's file edited in the person's own app, saved back over MTP, cable pulled at every step.
mod mtp_save_back_test;
/// Two same-named items in a device folder, copied off: both land.
mod mtp_twins_test;
