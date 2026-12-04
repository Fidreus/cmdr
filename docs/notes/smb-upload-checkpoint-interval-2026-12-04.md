# SMB upload checkpoint interval on a real NAS (2026-12-04)

What a FLUSH checkpoint costs a streamed SMB upload, measured on David's QNAP, to pick `CHECKPOINT_EVERY`
(`crates/cmdr-smb/src/volume/checkpointed_write.rs`). The design it serves: `crates/cmdr-smb/DETAILS.md` § "Carrying an
upload on" (getcmdr/cmdr#444, #1027).

## Verdict

**64 MiB stays.** It costs 0.5–0.8 % of throughput (three runs), well inside the run-to-run spread, and an outage sends
at most 64 MiB plus a window again (about 1 s on this link). 16 MiB costs a steady 3–4 %; 128 and 256 MiB cost nothing
measurable but double or quadruple what an outage resends.

## Method

- **Harness**: `smb_integration_checkpoint_cost` in `crates/cmdr-smb/src/volume/checkpointed_write_integration_test.rs`,
  pointed at the NAS with its `CHECKPOINT_COST_*` variables, release build, run with `cargo test` (nextest's 30 s cap
  stops it):
  ```
  CMDR_MEASURE_CHECKPOINT_COST=1 CHECKPOINT_COST_HOST=192.168.1.111 CHECKPOINT_COST_SHARE=naspi \
    CHECKPOINT_COST_USER=david CHECKPOINT_COST_PASSWORD_COMMAND='security find-internet-password -s 100.127.48.122 -w' \
    CHECKPOINT_COST_MIB=1024 CHECKPOINT_COST_ROUNDS=5 CHECKPOINT_COST_INTERVALS_MIB=0,16,64,256 \
    cargo test --release -p cmdr-smb --features testing --lib -- --ignored --nocapture --exact \
    volume::checkpointed_write_integration_test::smb_integration_checkpoint_cost
  ```
- **What it times**: `SmbVolume::write_from_stream` of 1 GiB from an in-memory source into a `.cmdr-tmp-*` temp, the
  path a real upload streams through, with the checkpoint interval set per write (0 = never). Source bytes are built
  before the timer, so the number is the wire and the server.
- **Interleaved**: each round writes every interval once, and the order rotates per round, so drift lands on all alike.
  Five rounds, median reported, with the slowest and fastest run.
- **Client**: MacBook Pro M3 Max, macOS 27.2.1, Wi-Fi 802.11ax 5 GHz 80 MHz, −61 dBm, 648 Mbit/s transmit rate, RTT to
  the NAS about 2.8 ms. Cmdr at `7e121d96cc` plus this harness change, smb2 0.43.3.
- **Server**: QNAP TS-464 (Celeron N5095), QTS 5.2.9, ksmbd, SMB 3.1.1 with AES-128-GMAC signing. Pool `zpool2`: raidz1
  of four HDDs, no separate log device. Load average 2.5–3.5 from its own services, nothing else writing.
- **Two datasets**: the `naspi` share's root is `zpool2/zfs18` with `sync=disabled` (a FLUSH returns without touching
  the disks); its `takeout-2026-09` folder is the child dataset `zpool2/takeout2026` with `sync=standard` (a FLUSH
  commits the ZFS intent log to the HDDs), the case a stock NAS is in. Run C writes there with `CHECKPOINT_COST_DIR`.

## Results (2026-12-04, 01:53–02:16 CET)

MB/s, median of five (slowest–fastest); then the added time per checkpoint against the no-checkpoint median.

Run A, `sync=disabled`:

- none: 61.2 (60.7–61.7)
- every 16 MiB: 59.0 (57.9–59.5), +10.2 ms per checkpoint, −3.6 %
- every 64 MiB: 60.9 (59.2–61.0), +5.4 ms, −0.5 %
- every 256 MiB: 61.2 (48.4–61.7), +4.5 ms, 0 % (the 48.4 is one 22 s outlier)

Run B, `sync=disabled`:

- none: 61.0 (50.0–61.5) (one 21 s outlier)
- every 32 MiB: 60.0 (58.7–60.3), +9.7 ms, −1.6 %
- every 64 MiB: 60.5 (60.3–61.0), +10.1 ms, −0.8 %
- every 128 MiB: 61.1 (60.9–61.3), −2.0 ms, 0 %

Run C, `sync=standard`:

- none: 61.1 (59.4–61.7)
- every 16 MiB: 59.1 (58.1–59.2), +9.2 ms, −3.3 %
- every 64 MiB: 60.6 (59.7–60.9), +7.9 ms, −0.8 %
- every 256 MiB: 61.0 (60.3–61.3), +1.5 ms, −0.2 %

Raw per-run times (ms, interval, round): A: 0: 17,691 17,411 17,553 17,536 17,511; 16: 18,158 18,049 18,533 18,341
18,190; 64: 17,635 18,149 17,611 17,621 17,612; 256: 17,409 17,553 22,170 17,697 17,534. B: 0: 17,615 17,454 21,496
17,592 17,498; 32: 17,794 17,903 18,127 18,277 17,829; 64: 17,599 17,686 17,754 17,814 17,754; 128: 17,565 17,576 17,618
17,527 17,605. C: 0: 18,080 17,588 17,716 17,427 17,409; 16: 18,484 18,128 18,296 18,152 18,177; 64: 17,974 17,638
17,652 17,713 17,835; 256: 17,793 17,702 17,536 17,594 17,517.

## Reading it

- **A checkpoint costs about 8–10 ms here**, mostly the drained write window (the pipe empties and refills once), not
  the FLUSH: the `sync=standard` dataset, where the FLUSH really waits on the HDDs' intent log, costs about the same as
  the one where it's a no-op. So the price scales with round trips and window size, and stays near 1 % at 64 MiB on any
  link this fast or slower (a slower link takes longer per 64 MiB, so the share shrinks).
- **The Docker fixture said a checkpoint can make a write faster** (`crates/cmdr-smb/DETAILS.md` § "Carrying an upload
  on": bounded dirty data on overlayfs). On the NAS it doesn't; it's a small, steady cost.
- **Not measured**: a wired link (faster, so a larger share per checkpoint; at 110 MB/s a 64 MiB interval is 0.6 s, and
  10 ms is about 1.6 %), and a server whose FLUSH is slow (an SMR disk, a busy array).

## ❗ A `sync=disabled` dataset weakens the checkpoint's promise

A checkpoint promises every byte before it is on the server's disk. On `sync=disabled` the server answers the FLUSH
without writing anything, so after a NAS crash or power loss (not a clean reboot, not a network outage) ZFS rolls back
to its last committed transaction group, up to about 5 s old. Usually the temp comes back shorter than the checkpoint
and the resume refuses, which is safe. The narrow bad case: the rollback keeps the temp at exactly the checkpoint's
length while a WRITE from the window before it, answered out of order, sat in a later group, leaving a hole that the
length check can't see. Only the server can close this (`sync=standard`); Cmdr can't tell a FLUSH that was honored from
one that wasn't. Worth a sentence in the NAS docs, not a code change.

## Cleanup

Every temp and test folder was removed, including the copies QTS's recycle bin kept under `@Recycle/` (it keeps SMB
deletes, so the harness's own cleanup leaves them there).
