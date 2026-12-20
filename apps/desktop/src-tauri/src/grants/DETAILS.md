# Agent grants: details

## The store (G2a)

- **Facts, then a pure pick.** `store/select.rs` takes `Facts` (OS, entitlement fact, `E2E_HONORED`, Secret Service
  answered) and returns `Keychain`, `File`, or `None(reason)`. `GroupFact::Unreadable` behaves like `NotHeld` (never
  keychain by fallback) and is logged.
- **Entitlement read**: `SecCode::for_self` plus `SecCodeCopySigningInformation` with `kSecCSRequirementInformation`
  (the flag that returns the entitlements dictionary), looking for our group in `keychain-access-groups`. An unsigned
  binary (`errSecCSUnsigned`) is `NotHeld`. It's a hint for the pick, not the lock: AMFI refuses the keychain to code
  without the group whatever this says (`-34018`).
- **Keychain item**: service `com.veszelovszki.cmdr.grants`, account `grants-v1-<first 8 bytes of SHA-256 of the data
  dir, hex>`, group `83H6YAQMNP.com.veszelovszki.cmdr.grants`, accessible after first unlock this device only, no
  flags. One `PasswordOptions` shape for add, read, update, and delete (G2b's probe,
  `docs/notes/agent-access/unforgeable-grants-macos.md` § Closing the untested half). Not found is `Ok(None)`;
  `-34018` is `MissingEntitlement`; anything else `Unreadable` (read, delete) or `SaveFailed` (write). The payload is
  the set's JSON; a full set (64 allowed, 256 denials) is under 400 KB.
- **A test binary can't carry the profile**, so the real keychain calls are proven by G2b's probe and G12's signed
  check. The cells fake the item behind `ItemOps`, and one real cell asserts an unentitled binary gets
  `MissingEntitlement` on read, write, and delete under a test-only account (it can't reach anything real).
- **File format**: `cmdr-grants-v1 <hex HMAC-SHA256>\n<set JSON>`. The MAC covers the exact body bytes. The key
  (`agent-grants-key`, 32 random bytes) lives in `crate::secrets`, made on the first save. A missing key beside an
  existing file is `NotVerified`. A verified body that doesn't parse (another version, past a cap) is `Unparsable`;
  both move the file aside. The promise is `ResistsCasualEditing`, never "tamper-proof".
- **Launch**: `start_at_launch` opens off the main thread (the Linux Secret Service probe and the keychain can take a
  moment) and sets a `OnceLock` the grant book reads (`opened()`, `None` until done, which reads as no grants).
- **The notice**: `AgentGrantsSetAside` in the security log maps to `AccessNotice::AgentGrantsOff` (no store) or
  `AgentGrantsSetAside` (a fault). Launch facts fire before any window listens, so `security_notices` also holds them
  (`held_at_launch`, `take_launch_security_notices`) for the main window to replay; the toast id makes an event that
  also arrived replace itself.
- **Data wipe**: `WipeHost::forget_agent_grants` deletes the keychain item (only when this code is entitled for it).
  The file goes with the data dir and its key with the secret store's keys.
