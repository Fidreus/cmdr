# Worktree hooks: details

The contract is in `CLAUDE.md`. What the Cmdr hooks do to the Linux target volume (the copy, its locks, the swap, the
races, the numbers) is `scripts/check/checks/DETAILS.md` § "The Linux Docker lanes share an image and a build cache".
This file holds the decisions behind the hook mechanism itself.

## Decisions

- **Decision: the caller runs the MAIN CLONE's hooks, and a hook runs its own checkout's Go.** Why: the main clone
  exists at both events and holds the current policy; the worktree's copy may be missing (a base older than the hooks)
  or unmerged. After a merge the two are identical anyway.
- **Decision: the Linux-volume hook is a bash wrapper over a Go CLI (`scripts/check/linux-cache/`), like
  `stack-lease`.** Why: the volume name comes from `checkoutCacheKey` and the labels from the lane's constants; a shell
  copy of the key formula would be one more thing to pin with a test. The CLI costs ~0.5 s of `go run` when the build
  cache is warm.
- **Decision: the hooks take paths, not a slug or a branch.** Why: the volume key is the checkout's absolute path, and
  "merged" is read from git in both checkouts; a slug would make every project re-derive the paths. The wrappers make
  both paths absolute before `cd`-ing into `scripts/check`.
- **Decision: no hook seeds the Linux volume.** Why: most worktrees never run a Linux lane, and a volume per worktree
  read as the disk filling (`docker system df` counts each at ~15.5 GB). The lanes seed on first use instead
  (`scripts/check/checks/DETAILS.md` § "The Linux Docker lanes share an image and a build cache").
- **Decision: a hook decides "merged" itself, from git.** Why: `remove-worktree.sh --force` also removes unmerged work,
  so the flag can't mean "merged", and the hook is callable by hand too.

- **Decision: a light mode for edits that build nothing** (`--light`). Why: a docs fix waited ~21 s for a `node_modules`
  clone it never used (41–46 s on a busy Mac), and its teardown deleted a cloned `target/` (97 s then). A light worktree
  is the checkout and the branch: 1.4–1.6 s to make and 2.0–2.6 s to remove on the same busy Mac (three each,
  2026-12-22). `new-worktree.sh --warm <slug>` adds the clones when the job grows; `target/` comes from the seed, or
  from the main clone while the worktree is still on its commit.
- **Gotcha: no `pnpm` in a light worktree**: it would install `node_modules` before running any script. Call
  `./scripts/check-docs.sh` and `./scripts/land.sh` directly (`docs/guides/docs-fix.md`).

## The target seed

`scripts/check/targetseed/` keeps ONE seed for the host `target/`, at `<main>/.claude/worktrees/.target-seed/current/`:
the third-party build units of the last landed worktree that qualified. New worktrees clone it, because the main clone's
own `target/` goes stale (checks refuse to run there). ❌ Nothing here writes into the main clone's `target/`.

**Why no edit can read as already built.** The seed holds only finished units of packages `Cargo.lock` takes from a
registry or git, whose sources can't change under a unit's hash. Units are moved INTO a new tree one by one, so an
unknown package, a patched `vendor/` crate, `incremental/`, or a linked binary is out unless someone adds it. That makes
the usual questions moot: a seed's age against the checkout, the commit it came from, a checkout made mid-swap. The
tests set every source file to 2001 and the edits still go red.

- **Take** (teardown, one rename): the worktree is clean, its HEAD is a commit in `main` (local or `origin/main`),
  `rust-toolchain.toml` equals `main`'s, no cargo holds a build lock there, and the app crate finished compiling since
  the checkout. A rebase-merged or cherry-picked branch isn't in `main` by ancestry, so it's declined.
- **Keep** (detached, log at `.claude/worktrees/.target-seed.log`): prune (`targetprune/`), move the good units over,
  delete the rest, cap, compare with the seed in place, swap. A second teardown waits its turn (`.keep-lock`). What a
  stopped run leaves goes with the next keep or `pre-create`.
- **Swap**: two renames under an exclusive `.swap-lock`, which each clone holds shared. So a clone reads one whole seed,
  and a run stopped in between leaves no seed, never half of one.
- **Clone**: per file (`clonefile`; never per directory, see `~/.claude/docs/worktree-warm-start.md`), eight at once,
  into the caller's staging dir, then one rename. Another toolchain declines. Another `Cargo.lock` is fine: only the
  crates it moved rebuild.

Decisions:

- **Decision: each clone rewrites the paths in build script outputs.** Why: Tauri's plugins hand OUR build script lists
  of permission files by absolute path, inside the `target/` they were built in. The main clone's always exist; a landed
  worktree's are gone, so every build of the next worktree would stop there. Text files only (1,900 of them, 0.5 s); a
  unit whose output names a checkout file outside `target/` is left out. Not rewritten: a path compiled into a
  third-party binary, which would fail loudly, and none is known.
- **Decision: no `incremental/`.** Why: rustc hashes the working directory into its arguments, so in another checkout it
  prints "completely ignoring cache because of differing commandline arguments" (rustc 1.100.1, `-Zincremental-info`,
  2026-12-22). Every worktree cloned from the main clone has been carrying ~25 GB of it for nothing.
- **Decision: a new seed must not cover less** (nine tenths of the kinds of units, and under the same lockfile at least
  one unit the old one lacks), unless the old one is two weeks old. Why: a worktree that started cold and ran one lane
  would otherwise replace a full seed.
- **Decision: a worktree under an older `Cargo.lock` than `main`'s still seeds**, unless the seed in place comes from a
  newer commit. Why: `main` moves its lockfile most days, often while a branch lands (the first real teardown was
  declined for that), and cargo rebuilds only the crates that moved.
- **Decision: at most 25 GB apparent, and none kept under 30 GiB free.** Why: its real cost is whatever nothing else
  shares, so the apparent size is the ceiling. Over the cap, superseded units go first, then what the last lanes left
  alone, then what they used (`evictionOrder`). One missing unit rebuilds everything that depends on it.
- **Gotcha: "used" is only known right after a prune pass, and only if nothing else read the fingerprints.** A check
  run's pass comes BEFORE its lanes, and the next is an hour off, so `Keep` forces its own (`targetprune.RunNow`). And
  nothing in `targetseed/` opens a fingerprint file. The first real seed did neither: it dropped 471 `rustdoc` units
  minutes after their use and kept the superseded `debug` ones, and the next worktree's `rustdoc` rebuilt 860.

Measured 2026-12-22 on the M3 Max, with the main clone's third-party units (17,935 finished ones, 147k files, 40 GB
apparent, of which one generation is 12 GB) standing in for a worktree's, load 12–31:

- Moving them into a seed 3.6 s, cloning the seed 13–15 s. Cloning the main clone's whole `target/` took 62–80 s.
- `df` moved by ~100 MB for two full copies: file metadata.
- With the lockfile two dependency commits newer than the artifacts, the third-party half of the test build took 16 s
  and 1 GB of new blocks, and that of a check pass over a minute at one job. From a current seed: 1.6–4.5 s and under 50
  MB.
- In a clone whose source was deleted, 813 of 820 third-party check units were fresh, Tauri's included. The rest depend
  on a crate from `vendor/`, which always rebuilds.
- ❌ Don't promise the 35 s and 40 s of `docs/notes/check-cpu-contention.md`: those had valid incremental state.

Those cargo runs used a workspace wrapper that refuses to compile our own crates, so only third-party work counts.

A whole first run of each lane against a seed, same day, load 20–65. CPU is user seconds; compare it and not the wall
time, since lanes queue for shared cores. The first seed came from a worktree that ran the three lanes, the second from
the worktree cloned from that one:

- **The first seed, 25 GB** (10,002 units, all 4,015 kinds): `clippy` rebuilt 3 third-party units (279 s CPU),
  `rust-tests` 2 more (1,016 s), `rustdoc` 2 (145 s). Before the eviction fix, `rustdoc` rebuilt 860 (411 s).
- **The second, cut to 12 GB to make the cap bite** (5,691 units, the same 4,015 kinds): the same units rebuilt, at 293
  s, 1,059 s, and 142 s.
- What's rebuilt each time is `mtp-rs` and `tauri-plugin-dialog`, which depend on `vendor/` crates.
- **The three lanes use 2,975 units, 5.2 GB.** So the cap leaves room for the other lanes and for generations the prune
  hasn't dropped yet.

Tests: `targetseed/cargo_test.go` (real cargo on a throwaway workspace, no network) and `targetseed/targetseed_test.go`
(races, limits, leftovers). They need the pinned toolchain and APFS, so on Linux CI most of the clone half skips.

## What seeding buys the Linux volume, measured

2026-09-30, OrbStack, a tree with every source file's mtime set to "now" (what `git worktree add` produces) against a
reflink seed of a warm volume: `clippy-linux`'s cargo run took 47 s (the 13 workspace crates rechecked, every
third-party crate fresh), against about 90 s cold and under 1 s warm. Cargo judges a path crate by source mtime, and a
fresh checkout's mtimes are all newer than the seeded fingerprints, so a seed can't make the workspace crates fresh. End
to end, the same day: a worktree from `new-worktree.sh` (seeded in 0.8 s) ran `pnpm check clippy-linux` in 47 s.
(Seeding now happens in the lane's first run, not here; the numbers hold for either.)

❌ Don't reset unchanged files' mtimes to the main clone's to make the workspace crates fresh, here or for the host
`target/`: its artifacts name the main clone by absolute path, so tests would read the main clone's fixtures and clippy
would miss config edits, both silently. Evidence: `docs/notes/check-cpu-contention.md` § "Restoring the main clone's
mtimes is unsafe, and saves little".
