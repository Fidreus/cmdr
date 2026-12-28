# What several deletes at once bring on a server

A permanent delete on a server sent one file at a time, so the round trip set its speed (#2621). It now keeps several on
their way (`crates/cmdr-operations/src/delete/DETAILS.md` § "A few files on their way at once"), 16 unless the person
says otherwise in Settings > Advanced. This is what that does to the time a delete takes.

## Numbers

SFTP, one folder of 2,000 files of 12 bytes, the whole delete with its listing. The median of three runs, and the
spread.

| Round trip | 1 at once          | 4 at once          | 16 at once (default) | 32 at once         |
| ---------- | ------------------ | ------------------ | -------------------- | ------------------ |
| Loopback   | 1.03 s (1.02–1.04) | 0.53 s (0.53–0.54) | 0.21 s (0.19–0.21)   | 0.13 s (0.12–0.15) |
| 7 ms       | 21.5 s (21.5–21.5) | 5.61 s (5.60–5.64) | 2.43 s (1.87–2.51)   | 1.14 s (1.08–1.29) |
| 30 ms      | 68.6 s (68.6–68.8) | 17.7 s (17.7–17.8) | 8.26 s (7.29–8.53)   | 3.85 s (3.60–3.98) |

(2026-12-28, a 4-core Linux VM, release build, stock OpenSSH 9.6 in a container on the same machine.)

- **The default is eight to nine times as fast as one at a time** at both distances.
- **It isn't sixteen times as fast**, and nobody has looked into why. The engine isn't what holds it back: on a server
  double that takes exactly one round trip per delete, the round trips overlap fully (`overlap_tests.rs`,
  `the_round_trips_overlap`).
- **One at a time is the new code with the setting at 1**, ❌ not the commit before it. On loopback it takes as long as
  the serial delete did in `packed-delete-last-look.md` (1.03 to 1.04 s there, on another machine).
- **Each file costs about 4 ms more than the round trip it was given**, since the relay that makes the distance is timed
  to the millisecond. So read the columns against each other, ❌ not as what a real link at that distance does.

**Not measured**: a real network or a real NAS, a server with slow disks, and SMB and WebDAV, which overlap at most 10
and 4 deletes.

## Measure again

```bash
apps/desktop/test/sftp-servers/start.sh minimal
cargo test --release -p cmdr-operations --test backend_suites overlapping_delete_bench \
  -- --ignored --nocapture --test-threads=1
```

The distance is made in the bench itself, by a relay that holds every byte for half a round trip each way: `netem` needs
a kernel module that not every machine has (this one didn't). `CMDR_BENCH_RTT_MS` and `CMDR_BENCH_AT_ONCE` take other
lists, `CMDR_BENCH_FILES` and `CMDR_BENCH_REPS` other sizes. These numbers came from a plain Ubuntu 24.04 container with
`sshd` on the fixture's port, since the fixture's own image couldn't be built there.
