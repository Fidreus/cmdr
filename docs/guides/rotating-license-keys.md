# Rotating the license signing keys

How David makes the offline backup key, how to switch signing to it, and how to retire a key that leaked. How the key
lists and signed formats work: `apps/desktop/src-tauri/src/licensing/DETAILS.md` § Signing keys.

Each key has an id: `k1` is the key every license so far is signed with, `k2` is the backup. ❌ Never reuse an id, even
after its key is gone. The next pair is `k3`.

**A build trusts only the keys compiled into it.** A backup helps only the installs of releases that already carry its
public half, so it has to ship long before it's needed.

## Make the backup pair

David does this alone, on his Mac, before the release that should carry it. ❌ The private half never goes on a server,
into a file, or into a chat, an agent's included.

1. Quit or pause every clipboard history (Raycast, Maccy, Spotlight's, …): they save what you copy to disk.
2. In Terminal, with no agent attached: `cd apps/api-server && pnpm install`. In Bitwarden, open a new item named "Cmdr
   license BACKUP signing key k2 (offline)". Then turn Wi-Fi off.
3. Run `node scripts/generate-keys.js --offline-backup`. Copy the private key into the open Bitwarden item, then press
   Enter in Terminal. The private key disappears, scrollback included, and the public key stays. No file is written.
4. Turn Wi-Fi on, save the item (Bitwarden can't save offline), and turn Wi-Fi off again.
5. Check the saved copy, still in `apps/api-server`. Run this, paste the private key from Bitwarden (nothing shows), and
   press Enter. It has to print the same public key:

   ```sh
   read -rs K; export K; node --input-type=module -e "import * as ed from '@noble/ed25519'; console.log(Buffer.from(await ed.getPublicKeyAsync(Buffer.from(process.env.K, 'hex'))).toString('hex'))"; unset K
   ```

   If it doesn't, delete the item and start over from step 2.

6. Copy the public key, which also clears the private one from the clipboard. Close the Terminal window, and turn Wi-Fi
   and the clipboard history back on.
7. In `apps/desktop/src-tauri/src/licensing/verification.rs`, add the public half to `PRODUCTION_KEYS`, in place of the
   marked comment:

   ```rust
   TrustedKey {
       kid: "k2",
       algorithm: KeyAlgorithm::Ed25519,
       public_key_hex: "<the public key>",
   },
   ```

   Add the same key to `PINNED_PRODUCTION_KEYS` in `verification_test.rs` beside it:
   `("k2", KeyAlgorithm::Ed25519, "<the public key>"),`

8. Run `cargo nextest run -p cmdr licensing::verification`, commit, and land. It fails on a cut-off key, a placeholder,
   a test key, two different pastes, or an id used twice. ❗ It can't tell a private key from a public one, so compare
   what you pasted with the line under `PUBLIC KEY` before you commit.

## Switch to the backup

When: `k1`'s private half leaked, or Cloudflare no longer has it. First check that a release with `k2` in
`PRODUCTION_KEYS` has been out for a while.

1. In `apps/api-server`, run `npx wrangler secret put ED25519_PRIVATE_KEY_K2` and paste the private key from Bitwarden.
   New licenses still use `k1`.
2. Run `node scripts/check-signing-key.js --kid k2`. It asks the server for an answer signed with `k2` and checks it
   against the app's key list. ❌ Don't go on until it says the server signs with the `k2` the app trusts: with a wrong
   secret, buyers would get licenses no app accepts.
3. In `apps/api-server/wrangler.toml`, uncomment `LICENSE_SIGNING_KID = "k2"`, and land it. The deploy switches the
   signing.
4. Mint one: `node scripts/mint-license.js --email <your address> --note "Rotation check"`. Its `Offline key` has to
   start with `v2.k2.`. Activate it in the released app, then take it back:
   `node scripts/revoke-license.js --code <its code>`.
5. **Make the next backup, `k3`**, the same way, and ship it with the next release: `k2` is online now, so it's no
   longer a backup. On the server, `k3` also needs its secret's name in `apps/api-server/src/types.ts`, and in
   `SigningEnv` and `privateKeys` in `apps/api-server/src/licensing/signing-keys.ts`.

❌ Don't delete `ED25519_PRIVATE_KEY` if Cloudflare still has it: installs from before key ids accept `/validate`
answers from `k1` only. Without it they get no signed answer and keep their last known status.

What people see:

- **Licenses sold before the switch** keep working everywhere, offline too.
- **New licenses** start with `v2.` and need a release that has `k2`. An app that knows key ids but not `k2` says a
  newer Cmdr is needed. An app from before key ids says the key's format is different, so the email and support replies
  have to say "update Cmdr first".

To go back, comment `LICENSE_SIGNING_KID` out again and land it. `v2` licenses already sold keep working.

Try it in dev first: put `LICENSE_SIGNING_KID=k2` and `ED25519_PRIVATE_KEY_K2=<the test key's hex>` into
`apps/api-server/.dev.vars`. The dev list trusts that key. It's the public test fixture in
`apps/desktop/src-tauri/src/licensing/verification_test.rs`, which
`printf cmdr-TEST-ONLY-dev-license-key-2 | xxd -p -c 64` prints as hex.

## Retire a leaked key

A leaked key can mint licenses every install accepts, until a release drops it from the list. Installs that never update
trust it forever. Treat the leak as an incident first: `docs/security-incident-procedure.md`.

**Dropping a key also drops every license signed with it**, real ones included: the app reads them as no license, and
shows Personal. So for `k1`, that's every license sold before the switch. Weigh it: a license unlocks no feature, and a
made-up one is refused at its first check-in, unless it copies a real transaction id.

1. Switch to the backup (above), so nothing new is signed with the leaked key.
2. **Sign every license again** with the new key: same payload, new `fullKey` under the same short code in the
   `LICENSE_CODES` KV. There's no tool for this yet, so build and test it then. Back up the KV first
   (`apps/api-server/src/licensing/DETAILS.md` § License backups).
3. Email every license holder: update Cmdr, then enter the same short code again. An offline key from an old email stops
   working, so send the new one.
4. Give them time, then ship a release without the leaked key: delete its entry from `PRODUCTION_KEYS` and from the
   pinned list in `verification_test.rs`. For `k1`, the test that every list holds `k1` has to go too, on purpose.
5. Delete the leaked key's secret from Cloudflare once `/validate` traffic from older installs no longer matters.

**A leaked backup that never signed anything** costs no license: replace its entry with a new pair under a new id, and
ship that.
