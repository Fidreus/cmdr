//! Which macOS builds claim `cmdr://`: a published one, and no other.

use super::parse::SCHEME;

fn root(bytes: &[u8]) -> plist::Dictionary {
    plist::from_bytes::<plist::Value>(bytes)
        .expect("the plist parses")
        .into_dictionary()
        .expect("the plist is a dict")
}

/// macOS registers every bundle it sees, a worktree's build folder included, so a claim in the
/// shared `Info.plist` would let a local build take the links from the installed Cmdr.
#[test]
fn a_local_build_claims_no_scheme() {
    assert!(!root(include_bytes!("../../Info.plist")).contains_key("CFBundleURLTypes"));
}

/// ❗ `cmdr-cli` must stay out: it opens paths, so no web page may be able to fire it.
#[test]
fn a_release_claims_exactly_the_settings_link_scheme() {
    let release = root(include_bytes!("../../Info.release.plist"));
    let schemes: Vec<&str> = release
        .get("CFBundleURLTypes")
        .and_then(plist::Value::as_array)
        .expect("Info.release.plist declares CFBundleURLTypes")
        .iter()
        .filter_map(|claim| claim.as_dictionary()?.get("CFBundleURLSchemes")?.as_array())
        .flatten()
        .filter_map(plist::Value::as_string)
        .collect();
    assert_eq!(schemes, [SCHEME]);
    assert_eq!(release.len(), 1, "it adds the claim and nothing else");
}
