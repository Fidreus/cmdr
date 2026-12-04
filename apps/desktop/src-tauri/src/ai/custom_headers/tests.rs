use super::store::{save, status, store_key};
use super::*;
use crate::ai::api_keys::{self, AiApiKeyError};
use crate::test_support::isolate_secrets;

fn row(name: &str, value: &str) -> CustomHeaderInput {
    CustomHeaderInput {
        name: name.into(),
        value: Some(value.into()),
    }
}

fn kept(name: &str) -> CustomHeaderInput {
    CustomHeaderInput {
        name: name.into(),
        value: None,
    }
}

fn problems(rows: &[CustomHeaderInput], api_key_set: bool) -> Vec<(u32, CustomHeaderProblem)> {
    match validate(rows, &CustomHeaders::default(), api_key_set) {
        Ok(_) => vec![],
        Err(issues) => issues.into_iter().map(|issue| (issue.row, issue.problem)).collect(),
    }
}

fn one_problem(name: &str, value: &str) -> Vec<(u32, CustomHeaderProblem)> {
    problems(&[row(name, value)], false)
}

// --- Validation ---

#[test]
fn gateway_headers_are_valid_tokens() {
    for name in [
        "Ocp-Apim-Subscription-Key",
        "cf-aig-authorization",
        "x-portkey-config",
        "Copilot-Integration-Id",
        "HTTP-Referer",
        "X-Title",
        "x_underscore!#$%&'*+.^`|~",
    ] {
        assert_eq!(one_problem(name, "v"), vec![], "{name} is a valid header name");
    }
}

#[test]
fn a_name_that_isnt_a_token_is_refused() {
    for name in ["Has Space", "colon:name", "naïve", "tab\tname", "(paren)"] {
        assert_eq!(
            one_problem(name, "v"),
            vec![(0, CustomHeaderProblem::InvalidName)],
            "{name:?}"
        );
    }
}

/// Header injection: a value with a line break would start a second header (or a body).
#[test]
fn a_value_with_a_line_break_or_nul_is_refused() {
    for value in ["a\r\nX-Injected: 1", "a\nb", "a\rb", "a\0b"] {
        assert_eq!(
            one_problem("X-Key", value),
            vec![(0, CustomHeaderProblem::InvalidValue)],
            "{value:?}"
        );
    }
}

#[test]
fn reserved_names_are_refused_in_any_case() {
    for name in [
        "Host",
        "content-length",
        "CONTENT-TYPE",
        "Transfer-Encoding",
        "Connection",
        "Keep-Alive",
        "Upgrade",
        "TE",
        "Trailer",
        "Expect",
        "Accept-Encoding",
        "Proxy-Authorization",
        "proxy-anything",
    ] {
        assert_eq!(
            one_problem(name, "v"),
            vec![(0, CustomHeaderProblem::Reserved)],
            "{name}"
        );
    }
}

#[test]
fn duplicates_differing_only_in_case_are_refused() {
    let rows = [row("X-Key", "a"), row("x-key", "b"), row("X-KEY", "c")];
    assert_eq!(
        problems(&rows, false),
        vec![(1, CustomHeaderProblem::Duplicate), (2, CustomHeaderProblem::Duplicate)]
    );
}

#[test]
fn authorization_is_allowed_only_without_an_api_key() {
    let rows = [row("Authorization", "Token abc")];
    assert_eq!(problems(&rows, false), vec![]);
    assert_eq!(
        problems(&rows, true),
        vec![(0, CustomHeaderProblem::AuthorizationWithApiKey)]
    );
    assert_eq!(
        problems(&[row("authorization", "x")], true),
        vec![(0, CustomHeaderProblem::AuthorizationWithApiKey)]
    );
}

#[test]
fn half_filled_rows_say_what_is_missing_and_blank_rows_are_skipped() {
    let rows = [row("", ""), row("", "value"), row("X-Key", ""), row("  ", "  ")];
    assert_eq!(
        problems(&rows, false),
        vec![
            (1, CustomHeaderProblem::MissingName),
            (2, CustomHeaderProblem::MissingValue)
        ]
    );
}

#[test]
fn names_and_values_are_trimmed_and_the_typed_case_is_kept() {
    let headers = validate(
        &[row("  Ocp-Apim-Subscription-Key ", "  abc  ")],
        &CustomHeaders::default(),
        false,
    )
    .unwrap();
    let entries: Vec<(&str, &str)> = headers
        .entries()
        .map(|(name, value)| (name, value.to_str().unwrap()))
        .collect();
    assert_eq!(entries, vec![("Ocp-Apim-Subscription-Key", "abc")]);
}

#[test]
fn a_kept_row_takes_the_stored_value_and_needs_one() {
    let stored = validate(&[row("X-Key", "secret")], &CustomHeaders::default(), false).unwrap();
    let headers = validate(&[kept("x-key")], &stored, false).unwrap();
    assert_eq!(headers.header_map()["x-key"], "secret");
    assert_eq!(
        validate(&[kept("X-Other")], &stored, false).unwrap_err()[0].problem,
        CustomHeaderProblem::MissingValue
    );
}

/// The values are credentials: neither `Debug` nor reqwest's own header `Debug` may show one.
#[test]
fn debug_output_names_headers_but_never_shows_a_value() {
    let credentials = CloudCredentials::for_tests("sk-KEY-MARKER", &[("X-Gateway-Key", "VALUE-MARKER")]);
    for text in [
        format!("{credentials:?}"),
        format!("{:?}", credentials.headers()),
        format!("{:?}", credentials.headers().header_map()),
    ] {
        assert!(!text.contains("VALUE-MARKER"), "{text}");
        assert!(!text.contains("sk-KEY-MARKER"), "{text}");
    }
    assert!(format!("{:?}", credentials.headers()).contains("X-Gateway-Key"));
}

// --- CloudCredentials ---

#[test]
fn a_header_alone_carries_a_secret() {
    assert!(!CloudCredentials::default().carries_secret());
    assert!(CloudCredentials::key_only("k").carries_secret());
    assert!(CloudCredentials::for_tests("", &[("X-Key", "v")]).carries_secret());
}

#[test]
fn cross_origin_redirects_stop_while_any_custom_header_is_set() {
    assert!(CloudCredentials::key_only("k").allows_cross_origin_redirects());
    assert!(!CloudCredentials::for_tests("", &[("X-Key", "v")]).allows_cross_origin_redirects());
}

/// The backstop: a key and a custom `Authorization` arriving together (a hand-edited store) send
/// the key alone.
#[test]
fn the_api_key_wins_over_a_custom_authorization() {
    let headers = validate(
        &[row("Authorization", "Token x"), row("X-Key", "v")],
        &CustomHeaders::default(),
        false,
    )
    .unwrap();
    let credentials = CloudCredentials::new("sk".into(), headers);
    assert!(credentials.headers().authorization().is_none());
    assert_eq!(credentials.headers().len(), 1);
    assert_eq!(credentials.headers().entries().count(), 1);
}

#[test]
fn scrub_takes_out_the_key_and_every_header_value() {
    let credentials = CloudCredentials::for_tests("sk-1", &[("X-A", "alpha-secret"), ("X-B", "beta-secret")]);
    assert_eq!(
        credentials.scrub("echo sk-1 alpha-secret beta-secret ok"),
        "echo <redacted> <redacted> <redacted> ok"
    );
}

// --- Storage and IPC ---

#[test]
fn save_then_status_lists_names_and_fingerprints_but_no_value() {
    let _secrets = isolate_secrets();
    let outcome = save("custom", &[row("X-Gateway-Key", "VALUE-MARKER"), row("X-Route", "eu")]).unwrap();
    let SaveCustomHeadersOutcome::Saved { status: saved } = outcome else {
        panic!("expected Saved, got {outcome:?}");
    };
    let read = status("custom").unwrap();
    let names: Vec<&str> = read.headers.iter().map(|h| h.name.as_str()).collect();
    assert_eq!(names, vec!["X-Gateway-Key", "X-Route"]);
    assert_eq!(read.fingerprint, saved.fingerprint);
    assert!(!read.fingerprint.is_empty());
    let wire = serde_json::to_string(&read).unwrap();
    assert!(!wire.contains("VALUE-MARKER"), "{wire}");
    let wire = serde_json::to_string(&saved).unwrap();
    assert!(!wire.contains("VALUE-MARKER"), "{wire}");
}

#[test]
fn the_fingerprint_changes_with_any_value() {
    let _secrets = isolate_secrets();
    save("custom", &[row("X-Key", "first")]).unwrap();
    let first = status("custom").unwrap();
    save("custom", &[row("X-Key", "second")]).unwrap();
    let second = status("custom").unwrap();
    assert_ne!(first.fingerprint, second.fingerprint);
    assert_ne!(first.headers[0].fingerprint, second.headers[0].fingerprint);
}

#[test]
fn a_refused_save_changes_nothing() {
    let _secrets = isolate_secrets();
    save("custom", &[row("X-Key", "v")]).unwrap();
    let outcome = save("custom", &[row("X-Key", "changed"), row("Host", "evil")]).unwrap();
    assert!(matches!(
        outcome,
        SaveCustomHeadersOutcome::Refused { ref issues } if issues == &[CustomHeaderIssue { row: 1, problem: CustomHeaderProblem::Reserved }]
    ));
    let (headers, error) = read_for_backend("custom");
    assert!(error.is_none());
    assert_eq!(headers.header_map()["x-key"], "v");
}

#[test]
fn an_untouched_row_keeps_its_stored_value() {
    let _secrets = isolate_secrets();
    save("custom", &[row("X-Key", "kept-value")]).unwrap();
    save("custom", &[kept("X-Key"), row("X-New", "n")]).unwrap();
    let (headers, _) = read_for_backend("custom");
    assert_eq!(headers.header_map()["x-key"], "kept-value");
    assert_eq!(headers.len(), 2);
}

#[test]
fn saving_none_removes_the_entry() {
    let _secrets = isolate_secrets();
    save("custom", &[row("X-Key", "v")]).unwrap();
    save("custom", &[]).unwrap();
    assert!(read_for_backend("custom").0.is_empty());
    assert!(
        crate::secrets::store()
            .keys()
            .unwrap()
            .iter()
            .all(|k| k != &store_key("custom"))
    );
}

/// "Delete all Cmdr data" finds secrets through the store's `keys` listing, so the headers have
/// to show up there.
#[test]
fn the_entry_is_listed_for_delete_all_data() {
    let _secrets = isolate_secrets();
    save("custom", &[row("X-Key", "v")]).unwrap();
    let keys = crate::secrets::store().keys().unwrap();
    assert!(keys.contains(&store_key("custom")), "{keys:?}");
}

#[test]
fn authorization_can_be_saved_without_a_key_but_then_blocks_a_key() {
    let _secrets = isolate_secrets();
    let outcome = save("custom", &[row("Authorization", "Token abc")]).unwrap();
    assert!(matches!(outcome, SaveCustomHeadersOutcome::Saved { .. }));
    assert!(matches!(
        api_keys::save("custom", "sk-new"),
        Err(AiApiKeyError::AuthorizationHeaderSet(_))
    ));
    // Clearing the key is always fine.
    api_keys::save("custom", "").unwrap();
}

#[test]
fn authorization_is_refused_while_a_key_is_stored() {
    let _secrets = isolate_secrets();
    api_keys::save("custom", "sk-set").unwrap();
    let outcome = save("custom", &[row("Authorization", "Token abc")]).unwrap();
    assert!(matches!(
        outcome,
        SaveCustomHeadersOutcome::Refused { ref issues } if issues[0].problem == CustomHeaderProblem::AuthorizationWithApiKey
    ));
}
