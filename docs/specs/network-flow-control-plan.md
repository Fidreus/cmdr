# Network uploads pace themselves to the server

Design plan for [#2118](https://github.com/getcmdr/cmdr/issues/2118), part of the umbrella
[#2122](https://github.com/getcmdr/cmdr/issues/2122) (goals 1 and 2: a transfer never stops because WE sent faster than
the server could take, and we don't choke the server in the first place). Written 2026-12-19, before any code. Settled
constraints from David are restated in § "Fixed inputs" and not reopened here.

## Why this exists (the evidence)

From the error-report bundle of getcmdr/cmdr-reports#168 (a 155 GB, 9,177-file copy to a QNAP over SMB):

- **The window was always full.** Every stall dump reads `in_flight=10/10 walkers=10`, `driver=awaiting-tasks()`, at 236
  s, 785 s, 1,001 s, 1,137 s, 1,278 s, and again on the retry run.
- **Every file was waiting on the server's disk.** At 18:10:44 the 10 byte rows were all `flushing-destination`, for
  20–84 s each, on 64 MiB checkpoints and on the closing `finish()` of 17–40 MB `.mov` files.
- **FLUSHes piled up unanswered.** From 18:09:08 smb2 logged
  `outstanding request: cmd=Flush … sent 16–67 s ago, no response`, up to seven FLUSHes outstanding at once, every 10 s
  for minutes.
- **Our own send queue filled.** `slow send: cmd=Write, 524400 bytes took 5.2–11.0 s to reach the socket`, and at
  18:18:04 `cmd=Echo, 68 bytes took 7.3 s to reach the socket`: the liveness probe sat behind our WRITE data.
- **Then the verdict.** 18:28:03:
  `the server has put nothing on the wire for 17.6 s while work was outstanding and every ECHO probe went unanswered; declaring the session dead (waiting on cmd=Flush …) and failing 23 other waiter(s)`.
  The rest of the cascade (locked temps, re-sends from byte 0, three quick retries, the job ending) is #2119, #2120,
  #261, and smb2#67.

Nothing in today's pipeline reacts to any of that. The window is `transfer_concurrency` (the `network.smbConcurrency`
setting, default 10, clamped by the credit window), the checkpoint is a fixed `CHECKPOINT_EVERY` (64 MiB), and smb2's
connection write budget is a fixed 32 MiB. Each of those numbers was measured on a healthy server; none of them knows
when the server stops coping.

## Fixed inputs

- **One controller, in Cmdr.** It lives in `cmdr-operations`, backend-agnostic, serving SMB, SFTP, and WebDAV. smb2
  reports signals and obeys a cap (vdavid/smb2#68), and holds no policy.
- **Dynamic and reactive.** No guessed operating point: the window comes from measurements. Maximize throughput while
  staying respectful to the server.
- **Survival isn't this controller's job.** A wrong controller costs speed, never the transfer: #2119 (wait, don't burn
  retries), #2120 (reclaim temps), and smb2#67 (honest liveness) keep transfers alive.
- **Not magic.** Bounded (floor one file, ceiling today's limits), a pure deterministic core tested against simulated
  servers, every change logged with its reason, the current window visible in diagnostics and in the in-flight dump.
- **Checkpoint cadence adapts too**, replacing the fixed 64 MiB.

## Decisions

### 1. The knob: files in flight, plus a byte cap where the backend has one

The controller owns ONE state and drives up to three actuators from it:

- **`files`: the operation's `FileWindow` width**, live-resizable, between 1 and `transfer_concurrency(source, dest)`.
  This is the primary knob, and every backend has it.
- **`in_flight_bytes`: a cap on unanswered WRITE payload**, applied by the backend where it has one. Only SMB does
  (smb2's connection write budget, `Connection::set_write_budget`, already public; default 32 MiB, which is the
  ceiling). SFTP doesn't need one: an upload's outstanding data is already bounded by the server's 2 MiB SSH channel
  window whatever we ask for (`crates/cmdr-sftp/DETAILS.md` § "The write window"). WebDAV can't have one: a PUT is one
  streaming request.
- **`checkpoint_every`: the resumable-write FLUSH interval** (§ 6), applied by backends that checkpoint (SMB today).

**Why files rather than bytes as the primary**, though the issue's first sketch said bytes:

- **It's what hurt the server in #168.** The damage was ten concurrent fsyncs over ten files' dirty data, plus ten
  opens' worth of CREATE/CLOSE/rename churn for small files. Unanswered WRITE payload was bounded at 32 MiB the whole
  time and was not the problem by itself. The count governs concurrent commits, concurrent handles, and metadata load; a
  byte cap governs none of them.
- **Small files are op-bound, not byte-bound.** A tree of 50 KB files never fills a byte budget, so a byte-only knob
  can't pace a metadata storm.
- **It's the knob every backend shares.** WebDAV has nothing else, SFTP needs nothing else.

**Why the byte cap too, where it exists**: the count acts slowly. Shrinking `files` from 10 to 4 takes effect only as
in-flight files finish, which for a 4 GB file is minutes. The byte cap acts on the next WRITE. So a back-off cuts both
at once: the byte cap bounds what we push at the server right now, and the count settles the steady state.

❌ **Rejected: an engine-side byte gate in `CheckpointStream`** (park a chunk while the lane's handed-minus-acked bytes
exceed a budget). The acked count only moves when the writer is polled, so files parked on the gate stop polling their
own in-flight WRITEs and the budget can never come back: the deadlock smb2's `reserve_write_budget_or_drain` ordering
exists to avoid. The cap belongs in the backend, which knows how to drain its own frames first.

### 2. The signals, per backend

Three signal kinds feed one core. A backend contributes what it has; the core degrades gracefully when a kind is
missing.

- **Throughput (every backend, engine-side, no trait change).** Every streaming write already reports
  `StreamWriteProgress::bytes_written`, the bytes the destination ACKNOWLEDGED (SMB's answered WRITEs, SFTP's landed
  writes, WebDAV's handed-to-body count). The engine sums deltas per lane into a delivery rate, plus files completed per
  second for small-file work.
- **Commit latency (engine-side where `flushing` is reported, refined by backends).** A report marked `flushing: true`
  followed by the next report brackets one commit: its duration and the bytes it covered (`bytes_written` minus the
  previous `continues_from`). SMB sets it today for every checkpoint and the closing `finish()`, so SMB has a commit
  channel BEFORE smb2#68 lands. WebDAV adds one per PUT (time from the body's last byte to the 2xx, the server's store),
  and per chunk on Nextcloud. SFTP adds one per close.
- **Request latency (backend-reported samples).** Per request: class (`Data` for WRITE, `Commit` for FLUSH/close/PUT
  tail, `Meta` for CREATE, rename, SET_INFO, a small file's compound), bytes, on-wire time, outcome (answered, error,
  timed out).
  - **SMB**: smb2#68's observer. ❗ On-wire time starts when the request's last byte reached the socket, not when it was
    queued, so our own send queue (the 5–11 s `slow send`s above) never reads as server latency. That's smb2#67's
    correction, so #68's samples depend on it. Our send-queue time is reported separately as a link signal.
  - **SFTP**: `crates/cmdr-sftp/src/volume/writes.rs`'s `pump` owns its `FuturesUnordered`, so it times each positioned
    write itself (send to `SSH_FXP_STATUS`) and each close.
  - **WebDAV**: no per-request data latency (one long request); the PUT-tail commit sample above is what it has.
- **Faults (every backend, engine-side).** A transport fault, a `ConnectionTimeout`, a retry, an outage wait, and smb2's
  liveness reading (`connection_liveness`) all reach the core as events.

**Where a backend gives only throughput** (no samples, no `flushing`; S3 and NFS if they ever opt in), the core runs the
same algorithm with its latency term absent: the efficiency check alone (grow only while growth pays in throughput,
revert when it stops paying) plus the fault back-off. One algorithm, fewer inputs, ❌ never a second controller.

### 3. The control algorithm

A gradient controller in the Vegas / Netflix `concurrency-limits` Gradient2 family, with BBR's "did the extra window buy
throughput?" check and its periodic re-measure of the baseline. Concretely:

- **Rounds.** Decisions happen at round ends, on the existing one-second stall-watchdog tick (`STALL_TICK`), ❌ no new
  timer. A round lasts at least one tick and at least two smoothed commit latencies, so a change in `files` has time to
  show up before it's judged. A round that overlapped a pause, a foreground yield, or an outage wait for more than a
  quarter of its length is discarded, ❌ never judged.
- **Per round, per latency channel**: `now` = the median of the round's samples; `base` = the minimum of per-round
  medians over a sliding window of recent rounds (about 30 s). Data samples are bucketed by power-of-two size, since a
  512 KB WRITE and a 64 KB one differ for reasons that aren't load; commit samples are normalized per MiB committed.
- **Gradient**: `g = min over channels with enough samples of clamp(base / now, 0.5, 1.0)`. The most pessimistic channel
  wins: in #168, WRITEs into the NAS's RAM cache looked fine long after FLUSHes had gone to 20 s.
- **Startup**: begin at the lane's warm value (§ 4) or 1, and double `files` each round while `g ≥ 0.9` and the delivery
  rate grew by at least a quarter. Leave startup the first round either fails.
- **Steady**: `target = files × g + headroom`, where `headroom = sqrt(files)` only if the last growth step raised the
  rate by at least 5% (the efficiency check), else 0. Move a quarter of the way to `target` each round. A shrink from a
  soft signal (latency up 1.0–1.5×) needs two rounds in a row; `g < 0.67` shrinks at once.
- **Back-off (multiplicative)**: on a fault, a timeout, smb2 liveness leaving `Alive` while work is outstanding, or any
  request outstanding past half the backend's liveness window: `files` and `in_flight_bytes` halve (floors 1 and one
  frame), then two rounds of no growth. A round with zero bytes delivered while commits are outstanding counts once,
  then holds: halving every second through a single 156 s FLUSH would only pin the floor faster than the evidence.
- **Probe-down**: when a channel's `base` is older than its window, run one round at half `files` to measure it again,
  then restore. Keeps the baseline honest on a server whose other clients come and go.
- **The byte cap**: `in_flight_bytes = clamp(2 × rate × base_data_latency, one frame, 32 MiB)`, BBR's two
  bandwidth-delay products, while a data channel exists; the backend default otherwise.
- **Bounds**: `files` in `[1, ceiling]`, `in_flight_bytes` in `[one frame, 32 MiB]`, always. Nothing ever goes above
  today's limits.

The gains (0.5 clamp, quarter-step smoothing, `sqrt` headroom, 25% / 5% efficiency thresholds, two-round confirmation)
are structural, not operating points: they say how fast to move, not where to sit. They are tuned in the simulator
(§ 10) and pinned by its scenario cells, and each one is a named constant with a comment saying which scenario fails
when it moves.

**Two loops, separate timescales.** smb2 already runs a per-handle adaptive window (`write_behind.rs`: about
`rate × (RTT + headroom)` in flight per file, re-tuned per answer). That inner loop sizes ONE file to the LINK at RTT
timescale; this outer loop sizes the WHOLE LANE to the SERVER at round timescale (seconds). The byte cap bounds the
inner windows' sum, which they share fairly through smb2's budget semaphore. The timescale gap is what keeps them from
fighting.

### 4. Scope: per lane, warm across operations

- **One controller per destination lane** (`Volume::lane_key()`), in a registry on the engine's stores beside the probes
  (`state.scope().stores()`). With `LANE_BUDGET = 1` there is one operation per lane, so per-lane equals per-operation
  today; keying it by lane now is what makes #253 a split later instead of a rewrite.
- **Warm across operations.** The lane's state outlives an operation for 10 minutes of idleness, so the fifth queued
  copy to one NAS starts at half the last settled `files` instead of learning again from 1. After that it's forgotten
  (the server's load has moved on, and startup costs only a few seconds).
- **Attached only where it can help**: the destination is a network backend (`!operations_are_local()`), it opts in
  (`Volume::flow_control()` answers `Some`, § 7), and `transfer_concurrency > 1`. MTP (width 1, serial), ADB (1), local
  disks, and OS-mounted shares get exactly today's behavior.
- **Uploads only in v1.** A download's pain (a slow READ) doesn't wedge the server the way a FLUSH pile-up does. The
  core is direction-agnostic, so a later source-side attach is wiring, not design.
- **SMB lanes are per share, not per server.** Two shares on one NAS run two controllers. Both see the same disk's
  latency, and latency-based control backs off cooperatively, so they share rather than fight. A per-host flow key is a
  later refinement, and only if the test bed shows it matters.
- **#253 later**: when a lane admits several operations, the lane's `files` is split among them (equal shares, remainder
  rotated each round) and the byte cap is per connection, so two copies to one NAS together take what one would have.

### 5. Live-resizing the `FileWindow` without breaking its invariants

`merge_ctx.rs::FileWindow` becomes a semaphore with a target and a debt, the same shape as smb2's `WriteBudgetUnits`:

- **Grow**: pay down the debt first, then `add_permits`.
- **Shrink**: `forget_permits` what's free now; the rest becomes debt. The permit `reserve()` hands out becomes a
  `WindowPermit` wrapper whose `Drop` forgets the permit while debt remains, so a shrink lands as files finish and no
  running file is ever interrupted.
- **The invariants in `transfer/volume/CLAUDE.md` hold unchanged**: one window per operation (the controller resizes the
  one `MergeCtx.window`, ❌ never makes another); walkers still take no permit; width 1 can't deadlock (the floor is 1);
  MTP stays `FileWindow::serial()` (a controlled window is always a semaphore, even at width 1, and is only built where
  the ceiling is above 1).
- **The concurrent driver's source window stays at the ceiling.** Its `in_flight.len() < concurrency` loop admits
  top-level sources for preparation and conflict resolution; a FILE task then waits on `window.reserve()`
  (`copy_concurrent_task.rs`) before `copy_single_path` touches the destination. So shrinking the `FileWindow` alone
  throttles every byte, and the driver needs no second knob. ❗ M3 confirms nothing destination-side runs before that
  reserve.
- **The dump reads the live width.** `register_operation`'s `concurrency` becomes the ceiling, and the header gains the
  live value: `in_flight=4/10 flow=4(10) bytes=12MiB ckpt=192MiB steady`.

### 6. The adaptive checkpoint rule

Model a commit's cost as `t = t0 + k × bytes`: a fixed part (draining the write-behind window, a round trip, the
server's per-fsync overhead) and a per-byte part (the disk writing the data).

- **The per-byte part doesn't depend on the interval**: those bytes must reach the disk whatever the cadence. So `k`
  says nothing about how often to checkpoint. A high `k` is a slow disk, which is a `files` signal (§ 3), ❌ never a
  cadence one.
- **The fixed part is what an interval amortizes.** Keep it under a budget `f` of the transfer's time:
  `checkpoint_every = r_file × t0 / f`, where `r_file` is one file's share of the lane rate. `f = 1/64` (about 1.5%),
  the budget the measured QNAP sweet spot already spends (64 MiB cost 0.5–0.8% there,
  `docs/notes/smb-upload-checkpoint-interval-2026-12-04.md`).
- **`t0` and `k` come from a running two-parameter least squares** over the lane's recent commits, which naturally mixes
  sizes (64 MiB checkpoints and small files' closing `finish()`es). An unfit regression (negative `t0` or `k`, too few
  points, no spread in sizes) keeps the current value.
- **Bounds**: at least 16 MiB (where measured overhead turns to 3–4%), at most `max(64 MiB, r_file × 60 s)` capped at 1
  GiB, so an outage never re-sends more than about a minute of that file's work. Before any measurement: 64 MiB, today's
  value and the only prior we have.
- ❌ **Rejected: shrinking the interval when FLUSHes get slow.** That multiplies the number of slow FLUSHes. In #168 the
  FLUSHes were slow because ten files were dirtying the disk at once; the cure is fewer files, which § 3 does.
- **Why the old fixture result doesn't argue otherwise**: the Docker share wrote FASTER with checkpoints from 16 MiB up,
  because a FLUSH bounds the server's dirty data. That's a `k` effect, and bounding dirty data is what a smaller `files`
  and the byte cap do directly.

### 7. The `Volume` trait surface

In `cmdr-fs` (`crates/cmdr-fs/src/volume/`), one optional capability and two plain types:

```rust
pub enum RequestClass { Data, Commit, Meta }
pub enum SampleOutcome { Answered, Refused, TimedOut }
pub struct FlowSample { pub class: RequestClass, pub bytes: u64, pub on_wire: Duration, pub queued: Duration, pub outcome: SampleOutcome }
pub struct FlowLimits { pub in_flight_bytes: Option<u64>, pub checkpoint_every: Option<u64> }

pub trait FlowSink: Send + Sync { fn sample(&self, sample: FlowSample); }

pub trait FlowControlled: Send + Sync {
    /// Starts reporting samples; dropping the subscription stops them.
    fn subscribe(&self, sink: Arc<dyn FlowSink>) -> FlowSubscription;
    /// Latest wins; `None` restores the backend's default for that limit.
    fn apply(&self, limits: FlowLimits);
    /// Half of this is when an outstanding request counts as a back-off signal.
    fn liveness_window(&self) -> Option<Duration>;
}

trait Volume { fn flow_control(&self) -> Option<&dyn FlowControlled> { None } }
```

- **Why a capability object and not a `write_from_stream` parameter**: limits are LANE-scoped (one connection budget,
  one `WriteCheckpoints::every` per share), not per write, and a parameter would touch every backend's hottest method
  for a value most never read.
- **`sample` is called on the backend's hot path** (at 1 GB/s of 512 KB WRITEs, 2,000 calls a second): it must be O(1),
  allocation-free, and lock-free or nearly. The core's sink folds samples into the current round's fixed-size
  accumulators (per-class reservoirs for the median, counters), ❌ never a channel of owned events.
- **SMB** implements `apply` with `Connection::set_write_budget` on the transfer session's connection (re-applied when
  that session reopens, kept on `SmbVolumeInner`), and `WriteCheckpoints::every` (its `set_every`, test-only today,
  becomes the production path). `liveness_window` is smb2's.
- **SFTP and WebDAV** implement `subscribe` from their own write paths; their `apply` takes `checkpoint_every` as a
  no-op and has no byte cap.
- **Wrappers forward it** (`ForwardVolume`, the outage and traced test wrappers), as they forward `metadata` today.

### 8. Interplay with the rest of the transfer

- **Pause**: the controller freezes (no rounds judged, no decisions) and keeps its state; the first round after resume
  is judged normally. The window doesn't shrink on pause: nothing runs.
- **Cancel**: the controller detaches with the operation. A shrunk window delays nothing a cancel needs: the drain waits
  on in-flight files, which hold their permits, and a file waiting on `reserve()` has touched nothing (the drain
  deadline's abort tier already covers it).
- **Outage waits** (`volume_outage.rs`): the round is discarded and the controller enters `Frozen(outage)`. When the
  volume is back it resumes at half the pre-outage `files` and re-runs startup from there, since a server that just came
  back (or was restarted) is the least known state there is.
- **Retries** (#2119 asks that "retries go through the flow controller"): a retry runs inside `stream_pipe_file`, inside
  the leaf that already holds its window permit, so retries are bounded by `files` by construction. Each fault halves
  `files` and the byte cap, so a burst of faults can't turn into a retry storm.
- **Foreground yield**: a parked write is announced by `CheckpointStream`, and a round with much parked time is
  discarded like a paused one: a yield is a choice, not congestion.
- **The stall watchdog** stays independent: it reads the UI's counters and its own gate (liveness `Dead` AND
  `STALL_ABORT_AFTER`). The controller doesn't feed it and isn't fed by it, except that it shares the tick and its
  snapshot renders into the same dump. Lowering `files` makes the watchdog's job rarer, never different.
- **smb2's liveness (smb2#67)**: an honest verdict is what lets the controller's back-off actually bring a saturated
  server back instead of the session being torn down first. That's why #2118 goes last in #2122's order.

### 9. Not magic: logs, dump, diagnostics, and an escape hatch

- **Every change is logged at INFO with its reason**, under target `cmdr_operations::transfer::flow`, the lane through
  `LogPrivate`:
  `flow: files 8→4, in-flight 32→12 MiB, checkpoint 64→192 MiB (commit latency 6.1× baseline for 2 rounds; 41 MB/s)`.
  Unchanged rounds log a one-line summary at DEBUG.
- **The in-flight dump** carries the snapshot in its header (§ 5) and the last three decisions with reasons.
- **Diagnostics**: the lane snapshot (`files`, ceiling, byte cap, checkpoint interval, phase, baselines, rate, last
  reason) rides the operation's status for the MCP `operation_status` tool, so an agent can read it live.
- **Escape hatch for support**: `CMDR_FLOW=fixed` in the environment pins `files` at the ceiling and every limit at
  today's default, which is exactly today's behavior. Not a UI setting.

### 10. The simulated-server test harness

A deterministic discrete-event simulator, test-only, under `crates/cmdr-operations/src/transfer/flow/sim/`, driving the
SAME pure core production runs. No tokio, no wall clock, a seeded in-house PRNG (xorshift; no new dependency).

- **Server model**: a link (bandwidth, base RTT, jitter, send buffer), a write cache with a dirty-bytes limit, a disk
  draining it at a rate that can change over time, WRITE latency that rises once the cache is full (ZFS-style write
  throttle), FLUSH cost of `t0` plus the file's dirty bytes over the disk rate, queued behind other FLUSHes, and a
  "stops reading the socket while its disk waits" mode (Samba's one process per connection). Another client's load as a
  share of the disk.
- **Client model**: `files` streams with a per-file inner window, checkpoints every `checkpoint_every`, and the
  actuation delays production has (a `files` cut lands at file completion, the byte cap at once), emitting `FlowSample`s
  and progress exactly as the engine would.
- **Scenarios**, each a test cell with pass criteria:
  - Fast server (link-bound): throughput within 5% of the ideal, `files` settles below the ceiling when more doesn't
    pay.
  - Slow disk (the #168 shape, 9,177 mixed files): no request outstanding past half the liveness window, throughput
    within 10% of the disk's rate.
  - Disk that stalls 30–150 s then recovers: back-off within two rounds, no growth during the stall, back to steady
    within 30 s of recovery.
  - Flapping link: outage freezes and resumes at half, no oscillation between floor and ceiling.
  - Shared server (another client takes 0–70% of the disk, stepping): converges to the new share within 10 rounds each
    step.
  - Small files only, huge files only, and throughput-only mode (no samples).
- **Invariants on every cell**: `files` in `[1, ceiling]` and the byte cap in bounds on every round; same seed gives a
  byte-identical decision trace; every decision carries a reason; a golden trace per scenario (reviewed diffs when a
  gain moves).
- **Then real servers**: #2121's Samba fixture with cgroup `io.max` throttling (Docker cells for each scenario above),
  the SFTP and WebDAV fixtures with netem and `cmdr-webdav`'s `slow_server_test.rs` pattern, and #2121's QNAP benchmark
  recipe on the dedicated `cmdr-bench` share.

## Milestones

Prerequisites outside this issue, in #2122's order: #2121 (test bed) for M7; smb2#67 then smb2#68's samples for M5a's
data channel. M1–M4 don't wait on any of them.

1. **M1: core types and the pure controller** (`crates/cmdr-operations/src/transfer/flow/`: `signals.rs`,
   `controller.rs`, `checkpoint.rs`). The lead writes the types first (`FlowSample`, `Round`,
   `Decision { files, in_flight_bytes, checkpoint_every, reason }`) in one small commit, since M2 and M3 code against
   them. Unit tests per rule. One agent, M.
2. **M2: the simulator and its scenario cells** (`flow/sim/`). Parallel with M1's controller body once the types land.
   One agent, M. M1 and M2 iterate together on gains; the lead merges.
3. **M3: the resizable `FileWindow`** (`merge_ctx.rs`, `WindowPermit`, debt), plus the check that no destination work
   runs before a FILE task's `reserve()`. Extends `merge_window_tests.rs` and `copy_window_tests.rs` (grow mid-walk,
   shrink with every permit held, shrink to 1 then cancel, width-1 never deadlocks). Parallel with M1 and M2. One agent,
   S–M.
4. **M4: trait surface, engine signal tap, lane registry, shadow mode.** `cmdr-fs` types and `Volume::flow_control`,
   forwarding in every wrapper; the engine-side tap (progress deltas, `flushing` brackets, faults, pause, yield, and
   outage events); the lane registry with warm state; wiring into `copy_volumes_with_progress` and
   `move_volumes_with_progress`. The controller runs and logs, and renders into the dump, but APPLIES NOTHING. Ship this
   alone: real users' error bundles then show what it would have done, before it does anything. Needs M1 and M3. One
   agent, M.
5. **M5a: SMB** (`cmdr-smb`): `FlowControlled` with the byte cap on the transfer session's connection,
   `checkpoint_every` through `WriteCheckpoints`, and smb2#68's samples once released. **M5b: SFTP** (`cmdr-sftp`):
   samples from `pump` and close. **M5c: WebDAV** (`cmdr-webdav`): the PUT-tail commit sample, per chunk on Nextcloud.
   Three agents in parallel, one crate each, after M4. Each S.
6. **M6: turn actuation on**, with `CMDR_FLOW=fixed` as the escape hatch, the `CHECKPOINT_EVERY` constant retired to the
   "before any measurement" prior, and the `smbConcurrency` doc comments describing a ceiling. Needs M5a–c. One agent,
   S.
7. **M7: real-server cells** on #2121's fixture (each § 10 scenario), SFTP and WebDAV slow-server cells, then the QNAP
   benchmark. Needs #2121 and M6. One agent for the Docker cells; the QNAP run needs David (below).
8. **M8: docs**: the durable decisions move into `transfer/volume/DETAILS.md` (§ "One window for the whole operation"
   gains the live width), `cmdr-smb/DETAILS.md` § "Carrying an upload on" (the adaptive rule replaces the 64 MiB
   decision) and § "Copy concurrency and the credit window", a new `transfer/flow/` C+D.md pair, and this spec wiped per
   `docs/specs/DETAILS.md`. Rides along with M4 and M6 rather than waiting for the end.

Parallel lanes: {M1, M2, M3} together; then M4; then {M5a, M5b, M5c} together; then M6, M7.

## Risks

- **Oscillation on a noisy link** (Wi-Fi jitter reads as latency). Mitigations: medians not means, two-round
  confirmation for soft shrinks, the efficiency check before growth, and the simulator's jitter cells. If the field
  still shows sawtoothing, widen the round, ❌ don't add a dead band by hand.
- **Slow actuation without a byte cap** (WebDAV, and SFTP to a non-OpenSSH server with a big window): a cut lands at
  file boundaries only. Acceptable: those backends are capped at four files today and their servers take one request per
  connection.
- **A stale baseline after the server changes** (a disk spins down and up, a scrub starts). The probe-down round and the
  sliding window bound how long it can mislead.
- **The two loops fighting** (smb2's per-handle window and this). Mitigated by the timescale gap; M7 watches for it
  explicitly with smb2's `write_storm` example as a trace source.
- **Hot-path cost of samples.** O(1), allocation-free accumulation, measured in M4 with a release-build micro-bench
  against a 1 GB/s sample rate.
- **Commit samples include our own window drain**, so `t0` reads high when the byte cap is high. That's the honest cost
  of a checkpoint, so the rule is right to count it.
- **Docker fixture timing** on shared CI runners can make latency cells flaky. The pass criteria are ratios against the
  fixture's own measured baseline, never absolute milliseconds.

## Open questions

Technical, decided here unless M7's measurements say otherwise:

- **Concurrent commits.** Ten simultaneous FLUSHes may cost a ZFS pool more than ten in a row. A per-lane commit gate
  (at most a few FLUSHes in flight) is a cheap add if M7 shows it pays; not built until it does.
- **Lane granularity** (per share vs per host), § 4: revisit only on evidence.
- **Raising the ceiling for fast servers**: out of scope by the fixed inputs; the efficiency check would make it safe
  later.

Product calls for David (nothing in M1–M7 is blocked on them; defaults in brackets):

1. **The `network.smbConcurrency` setting becomes a ceiling.** Its label and description should say "at most" (copy for
   David to approve in M6). [Keep the slider, default 10, as the ceiling.]
2. **Whether the progress UI says when Cmdr is pacing itself** ("Going easy on your NAS: it's slow to answer"). [No UI
   in v1; logs, dump, and diagnostics only.]
3. **The QNAP benchmark run** (M7) needs David's TOTP code for the QTS API login when the `cmdr-bench` share is created,
   per #2121's real-NAS rules.
