/// A fixed token: no CLIP tower runs here, so the version never changes an embedding.
pub(crate) fn os_version() -> String {
    "non-macos".to_string()
}
