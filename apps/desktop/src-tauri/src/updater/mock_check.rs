//! The update check under `CMDR_MOCK_LICENSE=perpetual_updates_ended` (`licensing/mock.rs`): it finds a
//! made-up version the license doesn't include, with no request, so the question and both answers can
//! be tried in a dev build. There's nothing to download, so installing it stops there.

use super::{UpdateCheckOutcome, UpdateCheckTrigger, UpdateState, manifest, run_check};
use crate::server_request::ServerRequestError;

const PLATFORM_KEY: &str = "mock";

pub(super) async fn run(
    trigger: UpdateCheckTrigger,
    state: &UpdateState,
    current_version: &str,
) -> Result<UpdateCheckOutcome, ServerRequestError> {
    let body = serde_json::json!({
        "version": "99.0.0",
        "pub_date": "2099-01-01T00:00:00Z",
        "platforms": { PLATFORM_KEY: { "url": "https://example.invalid/Cmdr", "signature": "mock" } },
    });
    let keys = [PLATFORM_KEY.to_string()];
    run_check(trigger, state, None, current_version, &keys, || async move {
        manifest::parse(body.to_string().as_bytes()).map_err(ServerRequestError::unexpected)
    })
    .await
}
