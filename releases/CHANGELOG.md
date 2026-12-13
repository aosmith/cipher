# Cipher Release Changelog

## v0.4.8 - 2026-12-13

### The update nudge becomes impossible to ignore

- The update banner no longer has a dismiss control while an outdated
  build is running, and a "dismissed" flag left behind by an older
  version is ignored: the banner shows on every launch until the app is
  actually updated.
- The Download button now opens https://cipher.social/download.html in
  the system browser through tauri-plugin-opener. The shell plugin's
  open command had been failing silently on Android the whole time, it
  is deprecated and spawns a desktop opener binary that does not exist
  on the phone, which is why the button appeared to do nothing. The
  opener permission is scoped to cipher.social and aosmith/cipher on
  GitHub, mirroring the client-side download link validation.
- The public site gained a download page that fills its version and
  per-platform links from version.json at load time, so it needs no
  per-release edit; version.json now also carries linux deb and rpm
  links.
- Verified on the TCL test phone: upgraded over 0.4.6 with the account
  intact, the undismissible banner renders through the installed app's
  own code, tapping Download brings Chrome to the front on the new
  page, and scripts/check-16kb.sh passes on the release APK.

## v0.4.7 - 2026-12-13

### Toolchain refresh and 16 KB page-size support

- The Android build now passes Google Play's 16 KB page-size check. The
  one stale library, the CameraX image helper, came from the
  barcode-scanner plugin pinning a four-year-old camera-core; bumping
  the plugin brings 16 KB-aligned builds of its own, and the packaging
  workaround that used to hide the problem is gone. The Pixel 9
  compatibility dialog no longer appears, and `scripts/check-16kb.sh`
  gates every release build from here on.
- The whole stack moved to what Tauri 2.13 templates ship: tauri and
  its plugins, Android Gradle Plugin 9.5, Gradle 9.9, Kotlin 2.2, plus
  rusqlite 0.44, the dalek crates at 3.0, iroh 1.7 with gossip 0.103
  and blobs 0.105, argon2 0.6, bip39 3.0 and rand 0.10. Recovery-phrase
  hashing now lets argon2 embed a fresh salt in the PHC string, exactly
  as before, just no hand-rolled salt step.
- Gossip events gained a "lagged" signal from the library: when our
  receive queue overflows we now clear the backfill rate-limits and
  re-sync instead of silently dropping content, and any future event
  kind gets logged rather than ignored.
- Verified on both test phones after full wipe: fresh accounts, invite,
  friendship, a post crossing the mesh in seconds with correct
  attribution, and the sign-out purge unchanged.

## v0.4.6 - 2026-12-12

### Signing out wipes the device clean

- Sign-out now purges every local byte - all database rows, the device
  keypair, the blob store and the web session - instead of only clearing
  the login cookie. Getting back in always means restoring from your
  recovery phrase, so nothing from the old session is worth keeping.
- This fixes the misattribution that bit the last beta round: the old
  user's row, private key included, survived logout, so the next account
  on the device kept posting signed with the previous identity and
  friends saw the old display name on your invite code until a restart
  healed it. With the table emptied there is no residue to inherit.
- The wipe lands as one command: it shuts the P2P network down first so
  the blob store is closed, empties all 26 tables, VACUUMs and truncates
  the WAL, then deletes the keypair and blob directories. The default
  app settings (device id, storage limits) are re-seeded afterwards -
  without that, creating the next account died on a missing device_id.
- Saving your bio no longer throws on an undefined session object.
- Verified on two phones: Alex invites Cody, the handshake names both
  sides correctly, a post crosses the mesh in seconds and resolves to
  its real author; after a sign-out the pulled database holds exactly
  one user and that user's own signatures.

## v0.4.5 - 2026-12-12

### Friend requests survive a disconnected peer

- Paste a friend's invite link while their node is still unreachable and
  the request no longer disappears: it is re-sent every presence cycle
  until the other phone receives it, then stops once the answer comes
  back.
- The same repair covers acceptances. If your FriendAccepted reply is
  lost, the sender still learns on the next cycle that you accepted.
- Both re-send loops had been querying the connections table with the
  user id as text while the ids are stored as bytes, so they matched no
  rows at all and logged "nothing to resend" forever. The queries now
  bind the id the way every other connection query does, and a new
  two-phone test covers request, receive, accept and promote.

## v0.4.4 - 2026-12-12

### Profile pictures

- Set a photo in Settings -> Profile ("Choose photo"); it replaces your initials
  in the composer, on your posts and in your friends' friend lists. The app
  crops and shrinks it to a small square on your device first.
- Your picture is signed like your posts and sent encrypted to your friends when
  you change it and when they catch up; they keep it only if it verifies against
  your key, and an older picture never replaces a newer one. "Remove picture"
  brings your initials back everywhere.
- Removed the old Edit Profile page: it could not open, and its upload saved a
  file path the app could not display.

### Layout

- Text boxes on phones (Bio, sign-up, Create Post, Add Friend) are centered
  under their labels, matching the buttons.
- The invite link on Add Friend is readable again (the Copy button no longer
  squeezes it to a sliver).
- The padlock in the top bar is aligned with the text.

## v0.4.3 - 2026-12-12

Wire and schema changes: this version cannot exchange posts, comments,
reactions or messages with earlier versions. Everyone should update.

### Signed content and author timestamps

- Every post, community post, comment, reaction and direct message is signed by
  its author before it leaves their device, over its content, ids and
  `posted_at` (the author's clock). Receivers verify the signature against the
  identity key they already hold for that person and drop anything that fails;
  nobody can alter, forge, back-date or retract someone else's content.
- Times shown and sort order now use the author's signed `posted_at` instead of
  when a device happened to receive the item. Catch-up re-sends keep the
  original time (they previously showed up as "just now").

### Restore from your recovery phrase

- Re-adding friends works: a friend who still has you answers your new request
  automatically, and stops encrypting to the key your old install lost.
- Your content comes back: friends hand back your posts, comments, reactions and
  your conversations with them, each verified against your own key. The same
  mechanism keeps your devices in step through your friends.

### Friends and notifications

- Fixed "Friend request accepted" / "New friend request" pop-ups repeating
  forever (re-sent handshakes, and crossed requests when two people scan each
  other).
- You now get a notification when a friend reacts to one of your posts.

### App

- Update check: once a day the app checks cipher.social for a newer version and
  offers a download.
- Press and hold (or right-click) an image to save it.
- Fixed a dark bar above the bottom tabs in landscape (and on desktop).
- The green padlock icon replaces the lock emoji in the top bar.

## v0.4.2 - 2026-12-11

### UI

- New app icon: a pixel-art padlock, on every platform (macOS, Windows, Linux, iOS and
  Android), centred with white space around it. Desktop icons use a white rounded tile;
  phone icons sit on a white background. Android 8+ gets a proper adaptive icon so
  launchers can mask it to their own shape, and Android 13+ gets a themed (monochrome)
  icon that follows the wallpaper and light/dark theme when "Themed icons" is on.
- No page sits flush against the navigation bar any more. The breathing room added to the
  feed composer in v0.4.1 now comes from the shared page container, so Create Post,
  Messages, Friends, Add Friend, Groups, Group detail and Settings all get the same spacing.

## v0.4.1 - 2026-12-11

### UI

- Relative timestamps now stay current. Post, comment, thread and friend-list times were
  formatted once at render, so a feed left open could show "1h ago" for hours. Every label
  now carries the raw epoch it was derived from, and a 60s ticker rewrites the displayed
  text in place; the full timestamp remains on hover.
- The feed composer no longer sits flush against the navigation bar; it now has top margin
  so the input reads as its own row.

## v0.4.0 - 2026-12-11

### Connection Reliability

This release fixes the reconnect failures seen during two-device beta testing on Android
(airplane-mode toggles, app suspend/resume, network switches).

- Friends added via QR code stored an empty relay address, so the device-discovery loop
  skipped them forever and they never reconnected after a network change. The discovery
  and friend-join paths now dial the bare NodeId and let iroh resolve the address through
  DHT/DNS, only using the stored relay when it is a valid address.
- `recover()` was rebuilt to be cancellation-safe: all background loops restart before the
  first await. Previously a 10s command timeout landing between the stop and restart phase
  left every loop dead while health checks still reported a healthy connection.
- Resume from suspend on Android now actually recovers the P2P connection. The webview
  emits `app-backgrounding` on focus loss (the frontend listener existed with no emitter),
  and refocus or a browser online event forces an immediate `iroh_recover`, bypassing the
  debounces. iroh cannot observe Android network switches on its own, so recovery is
  driven from the app lifecycle.
- Presence announcements publish directly to the gossip topic instead of entering the
  500-row pending outbox, so presence can no longer be starved or evicted by content
  backpressure.
- Health reporting now gates on home-relay status and known peers, and the feed escalates
  recovery when the last broadcast is more than 300s stale.

### Cleanup

- Removed dead subscription machinery: `subscribe_with_bootstrap`, `unsubscribe_topic`,
  `ensure_global_topic_subscribed` and the pending-subscription queue.
- Pinned `@tauri-apps/plugin-barcode-scanner` to 2.4.0; the caret range let npm install
  2.5.3, which the Tauri CLI rejects with a hard version-mismatch error.
- Restored `capabilities/mobile-capability.json` so Android/iOS builds keep the
  barcode-scanner permissions needed for QR pairing.

## v0.19.0 - 2025-10-14

### Major Security Hardening Release

This release implements comprehensive cryptographic improvements and security hardening measures to enhance the privacy and security of the Cipher social network.

### Security Improvements

**Forward Secrecy**
- Implemented per-message ephemeral X25519 keys for perfect forward secrecy
- Messages can no longer be decrypted even if long-term private keys are compromised
- Each message uses a unique ephemeral key pair that is discarded after use

**Replay Attack Prevention**
- Added timestamp-based message freshness validation (5-minute window)
- Messages older than 5 minutes are automatically rejected
- Prevents attackers from replaying captured encrypted messages

**Enhanced Encryption**
- Upgraded from ChaCha20Poly1305 to XChaCha20Poly1305
- Extended nonce size from 96 bits to 192 bits for better collision resistance
- Maintains AEAD (Authenticated Encryption with Associated Data) properties

**Domain-Separated Key Derivation**
- Separate key derivation for signing keys vs encryption keys
- Uses domain separation prefixes: "cipher_signing_v1:" and "cipher_encryption_v1:"
- Prevents key confusion attacks between different cryptographic contexts

**Cryptographically Secure Random Salts**
- Generate unique 32-byte random salt for each user
- Uses ring::rand::SystemRandom for cryptographic security
- Database migration automatically adds kdf_salt column for existing users

**Private Key Protection**
- Enhanced serialization guards prevent accidental private key exposure
- Context-aware User model serialization (own vs others' private keys)
- Parameter filtering prevents private keys in application logs
- Private keys never transmitted over P2P network channels

### UI Improvements

**Mobile Navigation**
- Fixed mobile navbar left margin alignment issue
- Improved spacing and visual consistency on mobile devices

### Testing

**Comprehensive Test Suite**
- Updated cryptography tests for new domain-separated API (14/14 passing)
- Updated database tests for new schema (11/11 passing)
- Fixed libp2p network tests for new message format
- Refactored and cleaned up redundant test code
- All 25 core tests passing

### Technical Details

**Cryptographic Stack**
- Ed25519 for digital signatures and identity
- X25519 for encryption key exchange (with ephemeral keys)
- XChaCha20Poly1305 for AEAD encryption
- PBKDF2-HMAC-SHA256 (100,000 iterations) for key derivation
- ring crate for cryptographically secure random number generation

**Database Schema**
- Added kdf_salt column to users table (BLOB, 32 bytes)
- Automatic migration for existing installations
- Backward compatible with previous versions

### Files Changed

- Core security: crypto.rs, schema.rs, users.rs, friends.rs, user.rs
- Tests: cryptography_tests.rs, database_tests.rs, feed_with_posts_test.rs, libp2p_network_tests.rs
- UI: styles.css, index.html, main.js, navbar.js, p2p.js
- P2P: libp2p_commands.rs, libp2p_network.rs
- Build: Cargo.lock

### Upgrade Notes

- This release includes a database migration that adds the kdf_salt column
- Existing users will be automatically migrated on first launch
- No user action required - migrations run automatically
- Forward secrecy is enabled by default for all new messages

### Security Advisories

- Private keys are stored locally and never transmitted over P2P
- Users should keep their devices secure as private keys are stored on disk
- Consider using full-disk encryption for additional protection

---

## v0.18.8 - 2025-10-07

### Improvements

- Add Linux ARM64 package support
- Build system improvements
- UI refinements

## v0.18.7 - 2025-10-06

### Improvements

- Build system improvements
- UI refinements

## v0.18.6 - 2025-10-05

### Features

- Frontend testing infrastructure
- Build optimizations

## v0.18.5 - 2025-10-04

### Features

- Theme toggle
- Simplified friend addition
- P2P improvements
