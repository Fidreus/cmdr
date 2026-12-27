//! Which failed dials the app hears of as a tampering signal, and what each leaves the fallback notice.

use super::*;
use crate::testing::{Heard, RecordedEvents};
use cmdr_fs::testing::test_volume_id;
use smb2::types::Command;

/// A direct connection the server didn't confirm the negotiation for is told to the app
/// under the share's volume, like a refused signature is (#931); any other failure isn't.
#[test]
fn an_unconfirmed_negotiation_on_a_direct_connection_is_told_as_a_tampering_signal() {
    let events = RecordedEvents::default();
    let unconfirmed = smb2::Error::NegotiateValidationFailed {
        reason: "the server answered a different dialect".to_string(),
    };
    record_security_refusal(
        &test_volume_id("smb-nas-share"),
        &dial(unconfirmed, std::time::Duration::from_secs(1)),
        &events,
    );
    record_security_refusal(
        &test_volume_id("smb-nas-share"),
        &dial(smb2::Error::Timeout, std::time::Duration::from_secs(1)),
        &events,
    );
    assert_eq!(
        events.heard(),
        [Heard::DirectConnectionRefused(
            "smb-nas-share".into(),
            SecurityRefusal::NegotiationInvalid
        )]
    );
}

/// A direct connection whose sign-in reply was refused for its signature is told to the app
/// under the share's volume, as a direct connection's so its notice offers no Reconnect: the share
/// stays on the kernel mount, with no Cmdr session to reconnect (#1007).
#[test]
fn a_refused_signature_on_a_direct_connection_is_told_as_a_tampering_signal() {
    let events = RecordedEvents::default();
    let refused = || smb2::Error::SignatureInvalid {
        command: Command::SessionSetup,
        message_id: smb2::types::MessageId(3),
        reason: smb2::error::SignatureFailure::Mismatch,
    };
    record_security_refusal(
        &test_volume_id("smb-nas-share"),
        &dial(refused(), std::time::Duration::from_secs(1)),
        &events,
    );
    assert_eq!(
        events.heard(),
        [Heard::DirectConnectionRefused(
            "smb-nas-share".into(),
            SecurityRefusal::ReplySignatureInvalid
        )]
    );
}

/// What the record answers decides whether the kernel-mount fallback notice still speaks: a
/// refused signature raises its own security notice, so the fallback's "Try connecting directly"
/// (which would only be refused again) stays quiet (#1013). An unconfirmed negotiation is
/// record-only, so the fallback's own sentence is what tells the person.
#[test]
fn only_a_refused_signature_hands_the_fallback_notice_to_the_security_notice() {
    let events = RecordedEvents::default();
    let second = std::time::Duration::from_secs(1);
    let refused = smb2::Error::SignatureInvalid {
        command: Command::SessionSetup,
        message_id: smb2::types::MessageId(3),
        reason: smb2::error::SignatureFailure::Missing,
    };
    let unconfirmed = smb2::Error::NegotiateValidationFailed {
        reason: "the server answered a different dialect".to_string(),
    };
    assert_eq!(
        record_security_refusal(&test_volume_id("smb-nas-share"), &dial(refused, second), &events),
        SecurityRecord::RaisesNotice
    );
    assert_eq!(
        record_security_refusal(&test_volume_id("smb-nas-share"), &dial(unconfirmed, second), &events),
        SecurityRecord::RecordOnly
    );
    assert_eq!(
        record_security_refusal(
            &test_volume_id("smb-nas-share"),
            &dial(smb2::Error::Timeout, second),
            &events
        ),
        SecurityRecord::NotASecurityRefusal
    );
}

fn dial(error: smb2::Error, slowest_attempt: std::time::Duration) -> FailedDial {
    FailedDial { error, slowest_attempt }
}
