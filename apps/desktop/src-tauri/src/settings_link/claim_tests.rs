//! Which builds claim `cmdr://`, and what each claim starts. The Store package's claim is held by its
//! own tool (`scripts/windows-package/`).

use cmdr_cli::launch_mode::LINK_FLAG;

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

/// ❗ `"%1"` last on the line, after the flag that ends the reading (`shell_open`'s `request.rs`).
#[test]
fn the_windows_installer_claims_exactly_the_scheme_and_hands_over_the_link() {
    let hooks = include_str!("../../windows/installer-hooks.nsh");
    assert!(hooks.contains(&format!(r#"!define CMDR_LINK_KEY "Software\Classes\{SCHEME}""#)));
    assert!(hooks.contains(&format!(
        r#"!define CMDR_LINK_COMMAND "$\"$INSTDIR\${{MAINBINARYNAME}}.exe$\" {LINK_FLAG} $\"%1$\"""#
    )));
    assert_eq!(hooks.matches("URL Protocol").count(), 1, "one scheme");
}
