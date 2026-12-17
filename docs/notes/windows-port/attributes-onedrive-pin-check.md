# Hand check: "Change attributes" keeps a OneDrive file's pin

**Status**: not run yet. CI's `windows-latest` has no OneDrive, so nothing automated can verify it.

**The claim under test**: a DOS-attribute write from "Change attributes" sends back the pin bits a file already wears
(`FILE_ATTRIBUTE_PINNED` `0x80000`, `FILE_ATTRIBUTE_UNPINNED` `0x100000`), so toggling Hidden, Read-only, System, or
Archive on a OneDrive file never changes "Always keep on this device" or "Free up space". The arithmetic is
`crates/cmdr-fs/src/metadata/platform/windows_attributes.rs::attributes_with_dos`, pinned by its pure tests; why it
matters: `crates/cmdr-fs/DETAILS.md` § "Changing attributes".

**Steps**, on a real Windows 10 or 11 desktop signed in to OneDrive, once the dialog ships:

1. In Explorer, set one OneDrive file to "Always keep on this device" (solid green check) and another to "Free up space"
   (cloud icon).
2. In Cmdr, toggle Hidden on, then off, on each through "Change attributes". Then Read-only on, then off.
3. After each step, check the file in Explorer: the status icon must not change, and `attrib <file>` must still show `P`
   (pinned) or `U` (unpinned) as before.
4. For the pinned file, wait a few minutes with OneDrive running: it must stay hydrated (its size on disk stays full).

**If it fails** (the pin flips): the word must leave the pin bits out instead, and the write may need `CfSetPinState` to
put the pin back. Record what happened here, dated, with the Windows and OneDrive versions.
