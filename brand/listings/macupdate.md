# MacUpdate listing

Live: https://cmdr.macupdate.com/ (accepted from the 2026-09-18 v0.46.0 submission, the first of three that went
through). Submission form: https://member.macupdate.com/content/submit (needs a MacUpdate member account). The same form
creates and modifies a listing: type `Cmdr` into "Modify an existing listing?" at the top to load this one.

Status: **v0.65.0 update prepared 2026-12-18, filled into the form in David's Chrome, not yet submitted.** It carries
version `0.65.0` and its Version changes; the Description and screenshots stay as v0.64.0 sent them (no claim became
false, and no reshoot since 2026-11-28). Submit, then ping the reviewer.

The previous one: **v0.64.0 update submitted 2026-12-10, exactly as the fields below have it (no new screenshots), and
David pinged the reviewer the same day.** Check the live page in a week or two. The fields below carry it: version
`0.64.0`, Version changes for v0.64.0 plus highlights from v0.62.0–v0.63.0 (neither got a submission), and four
Description edits for what shipped since the v0.61.0 text: a "Sync and compare" bullet (Synchronize folders and Compare
by content, both alpha), an "Archives" bullet (0.63.0's formats, 7z and password-protected compression, and 0.64.0's
e-books, iOS apps, and Python wheels), and custom themes in the Design bullet. The screenshots stayed the 2026-11-28 set
already on the listing (no reshoot since, so none were re-uploaded). The SMB speed edit below rode along.

The previous submission, a **screenshots-only update on 2026-11-28**, after the v0.62.0 release: the five PNGs converted
from the 2026-11-28 reshoot, the Download URL reset to the dynamic link (the form had loaded the pinned v0.53.0 URL
again), and the rest of the form left at what v0.61.0 sent. Version number stayed `0.61.0`; v0.62.0 got no Version
changes. Loading the listing left "Version changes" and "System requirements" empty, so both were refilled from this
file before submitting; check them every time, or a submit may blank them. The form also loads Price as `59.00`, which
went in as loaded (the live page shows "$59.00").

**Submitted with v0.64.0 (2026-12-10)**: the SMB bullet's speed claim (2026-12-03) matches the measured note
`docs/notes/smb-vs-macos-bench-2026-12-03.md` (its stock-config run) and the site's `apps/website/src/lib/smb-speed.ts`;
the live page says "up to 100x" until the update goes in. Change the number only together with that note.

v0.61.0 went live (checked 2026-11-28): submitted 2026-11-14, reviewer pinged the same day (the fields below are what
went in), with the screenshots converted from the 2026-10-26 masters. Before it, v0.53.0 was submitted 2026-10-15 with
the reviewer pinged the same day; the live page showed v0.46.0 then. The v0.47.0, v0.49.0, and v0.55.0 updates were
prepared but never submitted, and v0.54.0 and v0.56.0–v0.60.0 got none, so the v0.61.0 Version changes end with
highlights from v0.54.0–v0.60.0. The Description changed in three places since v0.53.0, each for a feature v0.61.0
graduated out of alpha: NFS joins "More servers", restic backups get a bullet, and the built-in chat reads "beta
version".

❗ **A submission sits unreviewed until David pings a MacUpdate reviewer directly.** The v0.46.0 one only went through
after a ping, and the earlier ones never did. The contact is in the vault's directory blitz plan (MacUpdate entry), so
every handoff ends with "submit, then ping". The v0.53.0 submission skipped v0.47–v0.52, so its Description picked up
what shipped in between (multi-rename, compare folders, folder sizes on demand, S3).

**The Download URL is the dynamic `getcmdr.com/download/latest/universal` link** (since the v0.61.0 submission), so it
never goes stale and downloads count toward MacUpdate. Loading the listing into the form on 2026-11-14 still showed the
pinned `github.com/vdavid/cmdr/.../v0.53.0/...dmg` URL and the old `vdavid/cmdr` support URL, so the v0.53.0 submission
didn't carry the dynamic link after all; always overwrite every URL field from this file. Their guidelines ask for "the
direct URL to the installer package (e.g., .pkg .dmg, .zip)", and this one takes 3 redirects to a signed
`release-assets.githubusercontent.com` blob URL that doesn't end in `.dmg` (verified 2026-09-18). The two submissions
that used it went unreviewed, but so did everything until a reviewer got pinged, so the missing ping, not the redirect,
is the likely cause. If MacUpdate ever refuses it, fall back to the version-pinned GitHub Releases URL
(`https://github.com/getcmdr/cmdr/releases/download/vX.Y.Z/Cmdr_X.Y.Z_universal.dmg`), bumped per release.

"Version changes" covers the release being submitted (the whole minor line, patches included, once patches start getting
skipped here); the Description carries everything older.

Refresh cadence and what to update per release: `docs/guides/releasing.md` § "Refreshing the app-directory listings".

The Description and Version changes fields take **HTML**, not plain text: `<p>`, `<strong>`, `<h5>`, `<ul>`, `<li>`.
Their own hint says to keep pricing and promotional text out of the description, so the license and price story lives in
the Price field and the note to the review team instead.

## 1. App and developer info

- **App name**: `Cmdr`
- **Developer name**: `David Veszelovszki`
- **Download URL**: `https://getcmdr.com/download/latest/universal?ref=macupdate.com` (dynamic, no bump per release; see
  the Download URL note at the top)
- **Product page URL**: `https://getcmdr.com`
- **Purchase URL**: `https://getcmdr.com/pricing`
- **Developer support URL**: `https://github.com/getcmdr/cmdr/issues`
- **Version number**: `0.65.0`
- **Price**: leave empty (their hint says empty means free). Cmdr is free for personal use; commercial licenses are sold
  on the purchase URL and explained to the review team below.

## 2. Details and description

### Short description

Their hint: a brief, compelling overview of the key value proposition, without the app name.

```
A blazing-fast, keyboard-driven two-pane file manager for macOS, with fully optional, privacy-first AI built in.
```

### Description

```html
<p>
  <strong>Cmdr</strong> brings the Total Commander experience to macOS, and (optionally, only if you enable it) adds AI
  features that genuinely help. Built with Rust, it's extremely fast and respectful toward your CPU, RAM, and disk.
</p>
<p>
  Cmdr is in open beta. It is well-tested, stable software used every day by the author and hundreds of early adopters.
  Feedback goes straight to the developer!
</p>
<h5>Core features</h5>
<ul>
  <li>
    <strong>Basics:</strong> Two panes, tabs, command palette, keyboard-first. Common shortcuts like F5 to copy, F6 to
    move, F8 to delete all work, and are remappable.
  </li>
  <li>
    <strong>Operations:</strong> Browse, copy, move, rename, delete, compress/decompress with accurate progress bars,
    honest ETAs, cancellation. Optimized for data safety, speed, and transparency.
  </li>
  <li>
    <strong>Advanced operations:</strong> Queue multiple file ops, send any of them to the background, pause/resume file
    transfers, view a full, searchable log of past operations, with rollback for anything that didn't permanently delete
    data.
  </li>
  <li>
    <strong>Sync and compare:</strong> Synchronize two folders on any two drives, servers, or phones, review the plan,
    and run it as one undoable operation. Compare two files side by side, text or binary. (Both alpha.)
  </li>
  <li><strong>Multi-rename:</strong> With patterns, counters, and search and replace, live preview, Undo.</li>
  <li>
    <strong>Archives:</strong> Browse zip, tar, 7z, RAR (alpha), and many more formats like folders, even e-books, iOS
    apps, and Python wheels. Create zip and 7z archives, password-protected if you like.
  </li>
  <li>
    <strong>Speed:</strong> Lists 50,000 files near-instantly, the built-in viewer opens a 10 GB file in a second,
    near-instant search.
  </li>
  <li>
    <strong>Accessibility:</strong> Follows macOS accessibility settings, works with VoiceOver, has WCAG 2.2 AA and
    APCA-verified contrasts, and everything works with the keyboard.
  </li>
  <li>
    <strong>Design:</strong> Looks good, has real dark and light modes, follows native macOS look and behavior. Custom
    themes too: the built-in Retro blue and Classic gray, or your own colors and fonts.
  </li>
</ul>
<h5>Extra features</h5>
<ul>
  <li>
    <strong>Phones:</strong> Full access to Android phones, Kindles, and cameras over MTP and PTP, up to 4x faster than
    Android File Transfer, no hacks needed, works out of the box with any USB cable. Also supports ADB over USB, and
    handles iPhones natively.
  </li>
  <li>
    <strong>SMB:</strong> Full access to network drives over a custom SMB implementation, which copies small files
    25–45x faster than macOS does and lists folders faster too. Copies within a share stay on the server.
  </li>
  <li>
    <strong>More servers:</strong> Full support for SFTP, NFS, WebDAV (Nextcloud and others), and S3 servers (AWS, R2,
    B2, and more), including cost estimates for S3 transfers.
  </li>
  <li>
    <strong>Backups:</strong> Browse restic backups on any drive or server like folders: open any snapshot read-only and
    copy files out.
  </li>
  <li>
    <strong>Indexing:</strong> (Optional) Keeps a (local&amp;private) full index of your disk to display live folder
    sizes and for near-instant search.
  </li>
  <li>
    <strong>Git:</strong> In Git repos, the commits, branches, worktrees, and stashes are browsable like normal folders.
  </li>
</ul>
<h5>AI features (entirely optional, can be fully local and private with a built-in LLM)</h5>
<ul>
  <li>
    <strong>Fully optional!</strong> With AI features switched off, Cmdr is a complete Total Commander-style file
    manager. Many people don't like AI features, and they are off by default.
  </li>
  <li>
    <strong>Model support:</strong> The default model runs on your Mac, so your data stays 100% private. You can choose
    to bring your own OpenAI, Claude, Gemini, etc. key, or point Cmdr at any OpenAI-compatible endpoint (like your
    ollama server) to use better models.
  </li>
  <li>
    <strong>Built-in chat:</strong> You can ask "Why is my Downloads folder so big?", "Summarize these three docs", etc.
    (beta version)
  </li>
  <li><strong>Natural-language search:</strong> "Find my tax report from last year" just works.</li>
  <li><strong>Smart selection:</strong> "Select all screenshots in this folder" selects your screenshots.</li>
  <li>
    <strong>Image indexing:</strong> (fully local and private!) "Find me all photos in this folder where a dog looks
    into the camera."
  </li>
  <li>
    <strong>Natural-language renaming:</strong> "Rename all these screenshots based on their content." The agent
    <strong>never</strong> actually renames stuff. It can only <em>suggest</em> write operations like renames! You are
    in charge of reviewing and applying them. And if you change your mind later, you can always roll back any past
    operations.
  </li>
  <li>
    <strong>File organization:</strong> "Clean up my Downloads folder" and the agent proposes each move for you to
    approve or reject.
  </li>
  <li>
    <strong>Proactive suggestions:</strong> The agent can also watch your folders and raise things on its own: "How
    about moving that vet invoice to your donkey's medical papers?" The agent can only <em>suggest</em> actions, you
    need to approve/reject.
  </li>
</ul>
<p>Cmdr is source-available under the Business Source License 1.1: https://github.com/getcmdr/cmdr</p>
```

### Version changes

Their hint asks for the changes in the current version, with `<h5>` section heads and `<ul>` lists. This covers v0.65.0
(no patches yet), minus its non-app entries, trimmed to the highlights. v0.64.0 was submitted, so no catch-up list.
MacUpdate takes `<p>` in this field too.

```html
<p>
  Three main things: F-keys that work on Macs whose top row sends brightness and volume, Change attributes, and archives
  inside archives. Plus about 30 fixes and speed-ups for huge selections.
</p>
<h5>New</h5>
<ul>
  <li>
    F-keys work without Fn: on a Mac whose top row sends brightness and volume, one toggle in Settings &gt; Keyboard
    shortcuts makes F1–F12 act as F-keys while Cmdr is in front, and puts your keyboard back when you switch apps.
  </li>
  <li>
    Change attributes (⌃A): set permissions (also on SFTP and NFS), macOS Locked and Hidden, or an SMB share's
    Read-only, Hidden, System, and Archive, optionally for what's inside, undoable from History.
  </li>
  <li>Browse archives inside archives, up to four levels deep, like backup.zip/logs.tar.gz/.</li>
  <li>Open self-extracting RAR .exe installers like any RAR.</li>
  <li>Search the viewer's Hex and Binary views by bytes, like 50 4B 03 04, even in multi-GB files.</li>
  <li>"Open with" for folders and mixed selections, led by the apps you picked before.</li>
  <li>Open a folder in a new tab from its right-click menu, or in the background with a middle click.</li>
  <li>Multi-Rename reads photo fields from Canon CR3, Fuji RAF, AVIF, JPEG XL, and 13 more RAW formats.</li>
  <li>Ask Cmdr (optional AI) proves duplicates byte for byte, and remembers why you rejected a suggestion.</li>
</ul>
<h5>Improved</h5>
<ul>
  <li>Huge selections are fast: ⌘A, copy, move, and delete on 200,000 files start in moments.</li>
  <li>
    Adding files to a big zip writes only the new part, and opening files inside a zip on a NAS is about 3.4x faster.
  </li>
  <li>⌘F's "photos" type finds HEIF, TIFF, AVIF, JPEG XL, and camera RAW files.</li>
  <li>"Tell me about this" is out of alpha, and shows an item's permissions.</li>
</ul>
<h5>Fixed</h5>
<p>About 30 fixes. The main ones:</p>
<ul>
  <li>Copies to another drive or a share cut resource forks over 4 KB short.</li>
  <li>Backing out of the delete dialog mid-confirm could still run the delete.</li>
  <li>A share mounted in Finder as a user got a guest session that refused every write.</li>
  <li>OneDrive files Cmdr didn't create wouldn't go to the trash.</li>
  <li>F3 on a cloud-only file timed out instead of waiting for the download.</li>
  <li>An operation waited out an SMB outage for 15 minutes after macOS mounted the share back.</li>
</ul>
```

### System requirements

```
macOS 12 Monterey or later, both Apple Silicon and Intel. macOS 10.15 Catalina and 11 Big Sur run on a best-effort basis.
```

## 3. Media

- **Icon**: `brand/logos/cmdr-512.png` (512x512, transparent)
- **Screenshots** (five, in this order): PNG conversions of the lossless WebP masters, since MacUpdate's uploader wants
  PNG. Run from the repo root; the output folder is gitignored, so the PNGs never get committed:

  ```bash
  magick brand/screenshots/app-main-light.webp brand/listings/macupdate-media/1-app-main-light.png
  magick brand/screenshots/app-main-dark.webp brand/listings/macupdate-media/2-app-main-dark.png
  magick brand/screenshots/search-light.webp brand/listings/macupdate-media/3-search-light.png
  magick brand/screenshots/chat-light.webp brand/listings/macupdate-media/4-chat-light.png
  magick brand/screenshots/settings-light.webp brand/listings/macupdate-media/5-settings-light.png
  ```

  - Five slots for eight masters, so the dark twins of search, chat, and Settings sit out: the main-view pair already
    shows both themes.
  - Re-run the commands for every listing update, since the masters change with each reshoot
    (`docs/guides/screenshots.md`).

## Comments for the review team

For an update, keep it short. The v0.65.0 update (draft, not yet sent):

```
Hi folks! This is the v0.65.0 update: new version number and version changes (F-keys without Fn, changing permissions and attributes, and archives inside archives). Thanks!

David
```

The v0.64.0 update (2026-12-10):

```
Hi folks! This is the v0.64.0 update: new version number, version changes (v0.64.0, plus highlights since v0.61.0), and a slightly updated description (folder sync, file compare, archives, and custom themes added). Thanks!

David
```

The screenshots-only update (2026-11-28):

```
Hi folks! A small one this time: fresh screenshots of the current UI. I also fixed the Download URL to our dynamic "latest" link (the form still had the old pinned v0.53.0 one). Thanks!

David
```

The v0.61.0 update (2026-11-14):

```
Hi folks! Thanks for listing Cmdr! This is the v0.61.0 update: new version number, version changes (v0.61.0, plus highlights since v0.53.0), a slightly updated description (NFS and restic backups added), and fresh screenshots. Thanks!

David
```

The note that went with the first (accepted) submission, kept for reference:

```
Hi folks!

(Sorry, but it's 2026, so I must note that this is 100% human-written content here. ↓ )

Cmdr is a two-pane file manager for macOS, written in Rust, in open beta. I'd love to get some early users to test-run it. It's a free app for individuals. Thanks for your work at MacUpdate!

I've submitted Cmdr twice before (most recently on 2026-07-29 I think) and didn't hear back either time, and I can't find a listing for Cmdr. If something in those submissions was missing, unclear, or disqualifying, I'd appreciate a line about what to fix. Happy to correct anything or provide whatever else you need.

My notes:
- The download URL points straight at the signed DMG on GitHub Releases. The app is dev ID signed and notarized by Rymdskottkärra AB (my Swedish company), and ships as a universal binary.
- I left the price empty because, as I said above, Cmdr is free for personal use. Work use needs a license ($59 once, 1 year of updates), see https://getcmdr.com/pricing.
- Source is available under BSL 1.1 at https://github.com/getcmdr/cmdr.
- Anything you need from me, write to me at hello@getcmdr.com and I'll answer usually the same day.

Thanks for the review!
David
```
