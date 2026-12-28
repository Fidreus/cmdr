//! The updater's two requests: the manifest and the artifact, each bounded in time and size, and the
//! artifact believed only once its signature holds.

use std::time::Duration;

use super::{UpdateDownloadError, manifest, signature};
use crate::managed_policy::Egress;
use crate::server_request::describe_error_chain;

// Per-call timeouts for the manifest fetch. The default `reqwest::get` client has no
// overall timeout. A stuck TCP handshake against the redirect target can hang for
// minutes before the OS gives up. These bounds keep a flaky network from looking like
// a hung app and stop the auto-error-reporter from firing on long hangs.
const MANIFEST_CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const MANIFEST_REQUEST_TIMEOUT: Duration = Duration::from_secs(30);

// Per-call timeouts for the tarball download. No overall `timeout` here: a 60+ MB
// download on a slow connection can legitimately take minutes. `read_timeout` bounds
// "no bytes received in N seconds" instead, which catches mid-download stalls without
// punishing slow-but-working networks.
const DOWNLOAD_CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const DOWNLOAD_READ_TIMEOUT: Duration = Duration::from_secs(30);

/// The most an update payload may weigh before the download stops: it's held in memory until its
/// signature verifies, so a host streaming without end can't fill it. The universal macOS archive,
/// the biggest, is about 120 MB (v0.61.0).
const MAX_UPDATE_PAYLOAD_BYTES: usize = 1 << 30;

/// Fetches and parses the manifest at `url`. Split from the command so a test can point it at a mock
/// server instead of the update endpoint.
///
/// The status is checked before the body is parsed (`server_request::send`): a 5xx or an HTML
/// maintenance page would otherwise read as "the manifest is malformed" and send whoever reads the log
/// to the wrong layer. A 2xx that doesn't parse (an HTML page with a 200, a truncated or non-UTF-8
/// body, a non-semver version, or a body over `MAX_MANIFEST_BYTES`, refused as it streams) is
/// `BadResponse`, which the frontend logs at error: Cmdr's server and this build disagree on the
/// contract. The frontend owns the log line, gated once per condition, so a Rust warn here would
/// only repeat it every poll tick. A slow body is bounded by `MANIFEST_REQUEST_TIMEOUT`.
pub(super) async fn fetch_manifest(
    url: &str,
) -> Result<manifest::UpdateManifest, crate::server_request::ServerRequestError> {
    let client = cmdr_http::client_builder()
        .connect_timeout(MANIFEST_CONNECT_TIMEOUT)
        .timeout(MANIFEST_REQUEST_TIMEOUT)
        .build()
        .map_err(|e| {
            crate::server_request::ServerRequestError::unexpected(format!(
                "update HTTP client: {}",
                describe_error_chain(&e)
            ))
        })?;
    let response = crate::server_request::send(Egress::UpdateCheck, client.get(url)).await?;
    let body = crate::server_request::read_capped(response, manifest::MAX_MANIFEST_BYTES).await?;
    manifest::parse(&body).map_err(|refusal| crate::server_request::ServerRequestError::BadResponse {
        detail: refusal.to_string(),
    })
}

/// Downloads the artifact at `url` and verifies it against `signature`. Split from the command so a
/// test can point it at a mock server. `bind_to` is the version the signature must name when the
/// install kind binds it there (Windows, Linux: [`bind_signed_version`]).
///
/// The status is checked before the bytes are trusted (`server_request::send`), so a 5xx
/// maintenance page reads as the host's bad moment rather than as an artifact that fails its
/// signature.
pub(super) async fn fetch_verified(
    url: &str,
    signature: &str,
    bind_to: Option<&semver::Version>,
) -> Result<(Vec<u8>, signature::VerifiedSignature), UpdateDownloadError> {
    let client = cmdr_http::client_builder()
        .connect_timeout(DOWNLOAD_CONNECT_TIMEOUT)
        .read_timeout(DOWNLOAD_READ_TIMEOUT)
        .build()
        .map_err(|e| {
            crate::server_request::ServerRequestError::unexpected(format!(
                "update HTTP client: {}",
                describe_error_chain(&e)
            ))
        })?;

    let response = crate::server_request::send(Egress::UpdateDownload, client.get(url)).await?;
    let bytes = crate::server_request::read_capped(response, MAX_UPDATE_PAYLOAD_BYTES).await?;

    log::info!("Downloaded {} bytes, verifying signature", bytes.len());
    let verified =
        signature::verify(&bytes, signature).map_err(|detail| UpdateDownloadError::SignatureMismatch { detail })?;
    if let Some(offered) = bind_to {
        bind_signed_version(&verified, offered).map_err(|detail| UpdateDownloadError::SignatureMismatch { detail })?;
    }
    log::info!("Signature verified");
    Ok((bytes, verified))
}

/// Refuses a signature that doesn't name the offered version. Windows and Linux can't open an
/// installer before it runs, so the signature's trusted comment (`--app-version`, covered by the
/// signature) is the one signed statement of which release the bytes are. Without it, an unsigned
/// manifest could pair a newer version number with an older genuine installer and roll the install
/// back. macOS reads the extracted bundle's `Info.plist` instead (`installer::refuse_unless_newer`).
///
/// A signature with no version is refused too: every Windows and Linux artifact is signed with one.
pub(super) fn bind_signed_version(
    verified: &signature::VerifiedSignature,
    offered: &semver::Version,
) -> Result<(), String> {
    let Some(signed) = verified.signed_version.as_deref() else {
        return Err(format!(
            "the signature names no version, so it can't vouch for {offered}"
        ));
    };
    match semver::Version::parse(signed.trim_start_matches('v')) {
        Ok(signed) if &signed == offered => Ok(()),
        _ => Err(format!(
            "the signature is for version {signed}, not the offered {offered}"
        )),
    }
}
