# File-list columns: first paint, Tags sort, and row memory (2026-12-20)

What the Tags and Attributes columns, their sorts, and the backend tag sweep (#2129) cost on a 200,000-row folder.
Answers the plan's invariant 2 (first paint with no Tags column and no tag sort is unchanged within noise).

## Method

- **Builds**: `e2e` profile (release, no LTO) of `main` at `2f981674f3` and of the branch at lane F's tip, both macOS
  arm64, each in its own worktree. Same profile on both, so the ratio is fair; absolute numbers are not a prod build's.
- **Folder**: 200,000 empty or small files in ONE flat folder, eight extensions, every 100th file tagged (2,000 tagged:
  half `Red`, half `Blue` + `Work`), written with `xattr -wx com.apple.metadata:_kMDItemUserTags`. Local APFS, warm.
- **Probe**: a throwaway Playwright spec drove the real app over MCP. Per run: navigate the left pane to a small folder,
  wait 1.5 s, start a clock, navigate to the big folder, stop when rows are painted and no loading cover shows (polled
  every 10 ms, so about ±15 ms). "First paint" is that time. Full view, Name sort.
- **Interleaving**: three fresh launches each, alternating main, branch, main, branch, main, branch; five navigations
  per launch and setting, so n = 15 per cell. Medians with min–max. The machine was shared: load average 3–11 during the
  rounds.
- **Two settings**: `listing.showTags` on (the default: Name shows dots, so a sweep runs after the listing completes)
  and off (no consumer of tags at all).

## Results

- **(a) First paint, Name sort**:
  - showTags on: main median **1,194 ms** (1,164–1,578), branch **1,220 ms** (1,166–1,280).
  - showTags off: main **1,186 ms** (1,146–1,601), branch **1,175 ms** (1,131–1,244).
  - Within noise: the two settings swap sign (+26 ms, −11 ms), and main's own spread is wider than the gap. An early
    five-run pair read +40 ms on the branch in both settings; at n = 15 it didn't hold. No regression, so nothing to
    fix.
- **(b) Time to a settled Tags sort** (branch only, `listing.showTags` off so the sort itself starts the read, 2,000
  tagged of 200,000, local):
  - Re-sort on an open listing: median **5.4 s** (5.1–7.0), about 37,000 files/s, with "Loading metadata…" over the
    retained rows throughout.
  - First load with Tags already the sort (the hold before the listing is cached): median **5.9 s** (5.6–10.6).
  - The old frontend sweep (about 400 round trips of 500 full rows) was never measured on this folder; the wins that
    matter are structural (no `getFileRange` beyond the visible range) and the SMB pool
    (`docs/notes/smb-finder-tags-2026-12-20.md`).
- **(c) Memory of the new `FileEntry` field**: `ListedFlags` is `Option<ListedFlags>`, two bytes, and `FileEntry` is
  pinned at 704 bytes (`crates/cmdr-fs/src/entry/listed_flags_test.rs`). With the 200k listing open and settled,
  `memory_diagnostics` read `rustHeap.inUseBytes` 307.4 / 307.3 / 308.8 MB on main and 304.5 / 304.7 / 304.6 MB on the
  branch: no growth. Footprint is dominated by allocator slack and varied 840–1,300 MB run to run on both builds (one
  main launch read 1,299 MB), so only `inUseBytes` is comparable.

## Finding on the side

The MCP `sort` tool with `by: "tags"` on an unsettled 200k listing answers "Action not acknowledged by backend within
1514 ms" while the sort goes on to hold and complete: the tool's ack window is shorter than the hold. The sort works;
the reply just says the outcome is unknown.
