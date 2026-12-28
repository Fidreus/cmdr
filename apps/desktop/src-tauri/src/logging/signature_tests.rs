use super::{ErrorSignature, FrontendLiterals, names_a_kind};
use crate::test_support::capture_logs;

fn text(signature: Option<ErrorSignature>) -> Option<String> {
    signature.map(|signature| signature.to_string())
}

/// ❗ Red here means every kind of error in the field gets a new signature, and a new card. The
/// values come from `printf 'eject\0Failed to emit volumes-busy-changed: {}' | sha256sum`.
#[test]
fn the_hash_never_changes() {
    assert_eq!(
        text(ErrorSignature::of_template(
            "eject",
            "Failed to emit volumes-busy-changed: {}"
        ))
        .as_deref(),
        Some("e_2899b6cd0c")
    );
    assert_eq!(
        text(ErrorSignature::of_panic(
            "cmdr_lib::crash_reporter::panic",
            "crates/cmdr-fs/src/example.rs",
            12
        ))
        .as_deref(),
        Some("e_bb93f52e59")
    );
    assert_eq!(
        text(ErrorSignature::of_frontend(
            "shortcuts",
            "Failed to save shortcuts: {error}"
        ))
        .as_deref(),
        Some("e_020f236e27")
    );
}

#[test]
fn the_target_and_the_template_both_count_and_stay_apart() {
    let of = |target, template| ErrorSignature::of_template(target, template);
    assert_ne!(of("eject", "it broke"), of("copy", "it broke"));
    assert_ne!(of("eject", "it broke"), of("eject", "it tore"));
    assert_ne!(of("ab", "c d"), of("a", "bc d"));
}

/// The bytes of the error, a path here, must not move the signature: it'd be a hash of the path.
#[test]
fn what_an_error_says_leaves_no_trace_in_its_signature() {
    let signature_of = |path: &str| {
        let ((), logs) =
            capture_logs(|| crate::log_error!(target: "test_target", "couldn't open {path}: {}", path.len()));
        let line = &logs[1].message;
        assert!(line.contains(path), "the log itself says which file: {line}");
        let start = line.find("(e_").expect("a signature") + 1;
        line[start..start + 12].to_string()
    };
    let one = signature_of("/Users/test_user_1/a.txt");
    assert_eq!(one, signature_of("/Users/test_user_2/secret/other.txt"));
    assert_eq!(
        Some(one),
        text(ErrorSignature::of_template("test_target", "couldn't open {path}: {}"))
    );
}

/// A triager matches a report's signatures to its log lines by this, so redaction has to let it through.
#[test]
fn a_signature_survives_the_reports_redaction() {
    let redaction = crate::redact::RedactionContext::for_test([0x42; 32], "ERR-NOTE1");
    let line = "Backtrace for [eject] (e_2899b6cd0c) it broke:";
    assert_eq!(redaction.redact_line(line), line);
}

#[test]
fn a_template_of_placeholders_alone_is_no_kind_of_error() {
    for bare in ["{}", "{message}", "{}: {error:?}", "", "[{a}] {b}\n", "{0:>width$}"] {
        assert!(!names_a_kind(bare), "{bare:?}");
        assert_eq!(ErrorSignature::of_template("ai", bare), None);
    }
    for worded in [
        "too early",
        "日本 {}",
        "{{literal}} x",
        "[copy] {what} failed",
        "Viewer {op} failed",
    ] {
        assert!(names_a_kind(worded), "{worded:?}");
    }
}

/// `{what} failed` takes many different bugs. As one kind, a new one would look known, and an install
/// that sent three of the others today would lose its only report.
#[test]
fn a_template_that_opens_with_a_placeholder_is_no_kind_of_error() {
    for open in ["{what} failed: {error}", "[{target}] {op} broke", "{{{what}}} failed"] {
        assert_eq!(ErrorSignature::of_template("ai", open), None, "{open:?}");
    }
    // The frontend's own ones, each logged for a whole family of actions.
    for (category, template) in [
        ("viewer", "{action} failed: {error}"),
        ("fileExplorer", "{what} failed: {error}"),
        ("transferProgress", "{op} error: op={operationId} {error}"),
    ] {
        let ours = FrontendLiterals::read();
        assert!(
            ours.categories.contains(category) && ours.templates.contains(template),
            "{template:?}"
        );
        assert_eq!(ErrorSignature::of_frontend(category, template), None, "{template:?}");
    }
}

#[test]
fn a_panic_outside_our_source_tree_has_no_signature() {
    for foreign in [
        "/Users/test_user_1/.cargo/registry/src/index/serde/src/lib.rs",
        "/rustc/0123abcd/library/core/src/option.rs",
        r"C:\Users\test_user_1\.cargo\registry\src\serde\lib.rs",
        "/Users/test_user_1/cmdr/crates/cmdr-fs/src/example.rs",
        "library/core/src/option.rs",
    ] {
        assert_eq!(ErrorSignature::of_panic("panic", foreign, 1), None, "{foreign}");
    }
    assert_eq!(
        ErrorSignature::of_panic("panic", r"crates\cmdr-fs\src\example.rs", 1),
        ErrorSignature::of_panic("panic", "crates/cmdr-fs/src/example.rs", 1),
        "a Windows build says the same place its own way"
    );
}

/// The place a real panic carries, so the rule above is about paths the compiler really writes.
#[test]
fn a_panic_in_this_file_has_a_signature() {
    let here = std::panic::Location::caller();
    assert!(
        ErrorSignature::of_panic("panic", here.file(), here.line()).is_some(),
        "{}",
        here.file()
    );
}

#[test]
fn a_frontend_line_is_signed_only_when_its_words_are_a_literal_of_the_source() {
    let signed = |category: &str, template: &str| ErrorSignature::of_frontend(category, template).is_some();
    assert!(signed("shortcuts", "Failed to save shortcuts: {error}"));
    // The same line with JavaScript's own interpolation, which only ever arrives rendered.
    assert!(!signed(
        "shortcuts",
        "Failed to save shortcuts: ENOENT /Users/test_user_1/x"
    ));
    assert!(!signed("shortcuts", "Failed to save shortcuts: "));
    // A category somebody computed.
    assert!(!signed("/Users/test_user_1", "Failed to save shortcuts: {error}"));
}

#[test]
fn the_frontend_list_is_in_the_binary() {
    let ours = FrontendLiterals::read();
    assert!(ours.templates.len() > 40, "{}", ours.templates.len());
    assert!(ours.categories.contains("viewer"));
}
