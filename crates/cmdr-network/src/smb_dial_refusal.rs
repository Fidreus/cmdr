//! Telling the app that a direct connection was refused as a tampering signal. Beside
//! `smb_connect_failure.rs`, which reads a failed dial and names none of the events, since
//! `events.rs` is built from its reasons.

use cmdr_fs::volume::VolumeId;
use cmdr_fs::volume::host::events::SecurityRefusal;
use smb2::ErrorKind;

use crate::events::NetworkEvents;
use crate::smb_connect_failure::FailedDial;

/// A direct connection the server didn't confirm the negotiation for, or whose sign-in reply was
/// refused for its signature, is a tampering signal, so the app hears of it under the share's
/// `volume_id`, beside a reconnect's (which the backend reports through the volume host). It has a
/// method of its own, so the app's notice offers no Reconnect: the share stays on the kernel mount
/// (#1007). Both upgrade paths call it on a failed dial. Read by kind, ❌ never the message.
pub(crate) fn record_security_refusal(
    volume_id: &VolumeId,
    dial: &FailedDial,
    events: &dyn NetworkEvents,
) -> SecurityRecord {
    match dial.error.kind() {
        ErrorKind::NegotiateValidationFailed => {
            events.direct_connection_refused(volume_id, SecurityRefusal::NegotiationInvalid);
            SecurityRecord::RecordOnly
        }
        ErrorKind::SignatureInvalid => {
            events.direct_connection_refused(volume_id, SecurityRefusal::ReplySignatureInvalid);
            SecurityRecord::RaisesNotice
        }
        _ => SecurityRecord::NotASecurityRefusal,
    }
}

/// What [`record_security_refusal`] did with a failed dial, which decides whether the kernel-mount
/// fallback notice still speaks for it. Mirrors `security_notices::notice_for` for the two direct
/// connection events: keep them in step.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SecurityRecord {
    /// Not a tampering signal; nothing recorded.
    NotASecurityRefusal,
    /// Recorded, with no security notice (an unconfirmed negotiation), so the fallback notice's
    /// own sentence is what tells the person.
    RecordOnly,
    /// Recorded, and it raises its own security notice (a refused signature,
    /// `AccessNotice::SmbDirectSignatureRefused`). The fallback notice stays quiet: its "Try
    /// connecting directly" would only be refused again (#1013).
    RaisesNotice,
}

#[cfg(test)]
#[path = "smb_dial_refusal_test.rs"]
mod tests;
