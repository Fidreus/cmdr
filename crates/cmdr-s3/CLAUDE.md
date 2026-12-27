# cmdr-s3

The S3 backend for AWS and every S3-compatible server (DETAILS § Providers): the protocol plus a `Volume` per place (a
bucket, or an account root listing them). Fixtures: `apps/desktop/test/s3-servers/`.

## Module map

- `acl.rs`, `sigv4.rs`, `encoding.rs`, `request.rs`, `ops.rs` (one builder per S3 call), `profile.rs` (preset → endpoint
  and what the provider enforces), `xml/`, `error.rs` (`S3Error`), `multipart.rs`, `metadata.rs`: pure values.
- `params.rs`, `refusal.rs` (`S3ConnectError` + the probe's table), `transport/` (`S3Client`; `answer.rs` reads what
  comes back; the only `reqwest` user), `routing.rs` (an AWS or Wasabi account root's per-bucket regions).
- `volume/`: a file per job: `mod.rs` (connect), `query.rs`, `listing.rs`, `streams.rs` (GET), `writes.rs` (PUT),
  `publish.rs` + `access.rs` (saves), `cut_off.rs`, `multipart_upload.rs` (+ the sweep), `upload.rs` (their shared
  types), `server_copy.rs`, `batch.rs`, `relist.rs`, `mutation.rs`, `paths.rs`, `reconnect.rs` (`http_session` hooks),
  `versioning.rs`; `testing.rs` + `testing/` (fixtures, `S3Target`), `live_*` (real accounts).
- `cost/`: the price table (`s3-prices.json`, byte-identical to `apps/api-server`'s), `Workload` (requests as the write
  paths send them), `Estimate`. ❗ A write path's request count changes → update its `Workload` method.

## Must-knows

- ❌ **Never classify by `<Message>`.** `<Code>` plus the status; a bodyless answer (every HEAD) by status alone.
- ❗ **`reqwest` stays in `transport/`**; every request goes through it inside `noting` (operations detect liveness).
- ❗ **Every request costs the user money.** ❌ No HEAD per child, no watcher, space poll, or index.
- ❗ **A write reports the date its HEAD answers** (`query::landed_modified`), ❌ never the listing's (#651).
- ❗ **A wrong secret is ambiguous**: Garage answers `AccessDenied`, so only `SignatureDoesNotMatch` /
  `InvalidAccessKeyId` (or R2's 401) are `KeysRejected`.
- ❌ **No `.timeout()` on a GET or an upload, never a buffered body** beyond one part. A 200 to a ranged GET is skipped
  locally. A buffered answer is capped (`read_capped`, `DETAILS.md` § "Responses").
- ❗ **Parse every success body**: Complete, CopyObject, UploadPartCopy, DeleteObjects can fail inside `200 OK`.
- ❗ **Keys are text, never paths, never trimmed**: a `.`/`..` segment is refused; keys spelling one app path (`a//b`)
  never list.
- ❗ **Writes go to the final key**. ❌ Nothing partial is ever published: bodies are buffered (≤ one part), a PUT holds
  its last piece for a Cancel check, and a cut-off PUT removes only what carries its own write token.
- ❗ **Pause parks requests (`stop_signal`), ❌ never holding one past `PAUSE_HOLD`**: R2 drops a silent body at ~15 s.
- ❗ **Profile capabilities are live-evidence allowlists, ❌ never a probe** (Garage 200s an ignored `If-None-Match`);
  `If-Match` rests on docs, so a HEAD backs it. Re-verify with `apps/desktop/test/s3-servers/live.sh`.
- ❗ **An upload is recorded before its first part**, and an abort counts only once a listing confirms it; the sweep
  aborts only recorded uploads, ❌ never one in flight.
- ❗ **A file beside a folder of its name lists as `<name> (file)`**: typed paths go through `paths.rs`, ❌ never
  `RemoteRoot` directly.
- ❗ **`delete` is one node** (`ENOTEMPTY` under a folder); `delete_directory` ❌ never reaches a same-named object.
  **`rename` moves one small file**; the rest is `RenameWork::CopyThenDelete`.
- ❗ **A save goes only over the object it was made from** and restates its ACL, tags, and the rest (`publish.rs`).
- ❗ **An overwrite off the `refuses_short_body` allowlist goes multipart**, even one part.
- ❗ **Server-side copy stays within one account**, matched on the concrete `S3Volume`, ❌ never a path. GCS has no
  `UploadPartCopy`: one `CopyObject` there.
- ❗ **No checksum headers; equal-size parts** (R2), a short tail per `ShortTail`. Streams sign `UNSIGNED-PAYLOAD`.
- ❌ **One unattended auth attempt, never a loop.**
- ❗ **A share link is a credential** (`ShareLink`): ❌ never logged, never across IPC.

Decisions, evidence: `DETAILS.md`, first.
