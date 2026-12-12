// Friend management tests for Cipher
// Tests adding friends, friend invites, QR codes, and friend discovery

use app::database::{FriendHandshakeOutcome, FriendHandshakePeer};
use app::Database;
use tempfile::TempDir;

#[test]
fn test_add_friend_bidirectional() {
    let temp_dir = TempDir::new().unwrap();
    let db = Database::new(&temp_dir.path().join("test.db").to_string_lossy()).unwrap();

    let (alice, _) = db
        .create_user_first_launch("alice".to_string(), Database::generate_device_id())
        .unwrap();
    let (bob, _) = db
        .create_user_first_launch("bob".to_string(), Database::generate_device_id())
        .unwrap();

    // Alice adds Bob
    db.add_friend(alice.id, bob.id).unwrap();

    // Bob adds Alice
    db.add_friend(bob.id, alice.id).unwrap();

    // Both should see each other in friends list
    let alice_friends = db.get_friends(alice.id).unwrap();
    let bob_friends = db.get_friends(bob.id).unwrap();

    assert_eq!(alice_friends.len(), 1);
    assert_eq!(bob_friends.len(), 1);
    assert_eq!(alice_friends[0].id, bob.id);
    assert_eq!(bob_friends[0].id, alice.id);
}

#[test]
fn test_add_friend_by_public_key() {
    // This test verifies adding a friend via sync and mutual add
    // Both users share the same database (single-device scenario)
    let temp_dir = TempDir::new().unwrap();
    let db = Database::new(&temp_dir.path().join("test.db").to_string_lossy()).unwrap();

    // Create both users in same DB
    let (alice, _) = db
        .create_user_first_launch("alice".to_string(), Database::generate_device_id())
        .unwrap();
    let (bob, _) = db
        .create_user_first_launch("bob".to_string(), Database::generate_device_id())
        .unwrap();

    // Alice sends friend request to Bob
    db.add_friend(alice.id, bob.id).unwrap();

    // Bob adds Alice back - this auto-accepts
    db.add_friend(bob.id, alice.id).unwrap();

    // Verify both see each other as friends
    let alice_friends = db.get_friends(alice.id).unwrap();
    let bob_friends = db.get_friends(bob.id).unwrap();
    assert_eq!(alice_friends.len(), 1);
    assert_eq!(bob_friends.len(), 1);
    assert_eq!(alice_friends[0].public_key, bob.public_key);
    assert_eq!(bob_friends[0].public_key, alice.public_key);
}

#[test]
fn test_friend_invite_creation() {
    let temp_dir = TempDir::new().unwrap();
    let db = Database::new(&temp_dir.path().join("test.db").to_string_lossy()).unwrap();

    let (user, _) = db
        .create_user_first_launch("alice".to_string(), Database::generate_device_id())
        .unwrap();

    // Create friend invite (1 use, valid for 24 hours)
    let invite = db.create_friend_invite(user.id, 1, 24).unwrap();

    assert!(
        invite.invite_code.len() > 0,
        "Invite code should not be empty"
    );
    assert_eq!(invite.creator_id, user.id);
    assert_eq!(
        invite.uses_remaining, 1,
        "Invite should have 1 use remaining"
    );
}

#[test]
fn test_friend_invite_usage() {
    // Invite codes are stored in the database, so both users need to share it
    // In real P2P, the invite code would be transmitted out-of-band (QR, link)
    // and the lookup would happen over the network. For testing, use shared DB.
    let temp_dir = TempDir::new().unwrap();
    let db = Database::new(&temp_dir.path().join("test.db").to_string_lossy()).unwrap();

    let (alice, _) = db
        .create_user_first_launch("alice".to_string(), Database::generate_device_id())
        .unwrap();
    let (bob, _) = db
        .create_user_first_launch("bob".to_string(), Database::generate_device_id())
        .unwrap();

    // Alice creates invite (1 use, 24 hours validity)
    let invite = db.create_friend_invite(alice.id, 1, 24).unwrap();

    // Bob uses invite code
    let result = db.use_friend_invite(bob.id, invite.invite_code.clone());
    assert!(result.is_ok(), "Using friend invite should succeed");

    // Verify friendship created (use_friend_invite creates with status='accepted')
    let bob_friends = db.get_friends(bob.id).unwrap();
    assert_eq!(bob_friends.len(), 1);
    assert_eq!(bob_friends[0].id, alice.id);
}

// QR code functions are implemented as Tauri commands in src/app.rs
// and tested via integration tests rather than unit tests since they require
// the full Tauri app state. The functions are:
// - generate_qr_code: Generates QR code PNG as base64 from any string data
// - generate_friend_qr_code: Generates cipher://add-friend URL and QR code
// - parse_qr_code_data: Parses cipher://add-friend URL into QrCodeData struct
// - scan_qr_code_from_image: Scans QR from image and parses it

#[test]
fn test_friends_of_friends() {
    let temp_dir = TempDir::new().unwrap();
    let db = Database::new(&temp_dir.path().join("test.db").to_string_lossy()).unwrap();

    let (alice, _) = db
        .create_user_first_launch("alice".to_string(), Database::generate_device_id())
        .unwrap();
    let (bob, _) = db
        .create_user_first_launch("bob".to_string(), Database::generate_device_id())
        .unwrap();
    let (charlie, _) = db
        .create_user_first_launch("charlie".to_string(), Database::generate_device_id())
        .unwrap();

    // Alice <-> Bob (friends)
    db.add_friend(alice.id, bob.id).unwrap();
    db.add_friend(bob.id, alice.id).unwrap();

    // Bob <-> Charlie (friends)
    db.add_friend(bob.id, charlie.id).unwrap();
    db.add_friend(charlie.id, bob.id).unwrap();

    // Mark friendships as accepted
    db.conn
        .lock()
        .unwrap()
        .execute("UPDATE p2p_connections SET status = 'accepted'", [])
        .unwrap();

    // Alice queries friends-of-friends
    let fof = db.get_friends_of_friends(alice.id).unwrap();

    // Charlie should appear as friend-of-friend (through Bob)
    let charlie_appears = fof.iter().any(|u| u.id == charlie.id);
    assert!(
        charlie_appears,
        "Charlie should be Alice's friend-of-friend"
    );
}

// export_friends_list and import_friends_list are Tauri commands in src/app.rs
// They are tested via integration tests since they require Tauri app State.
// - export_friends_list: Returns Vec<FriendExport> with display_name, public_key, bio, added_at
// - import_friends_list: Takes JSON string, returns FriendImportResult with added/skipped/errors

#[test]
fn test_recent_contacts_tracking() {
    let temp_dir = TempDir::new().unwrap();
    let db = Database::new(&temp_dir.path().join("test.db").to_string_lossy()).unwrap();

    let (alice, _) = db
        .create_user_first_launch("alice".to_string(), Database::generate_device_id())
        .unwrap();
    let (bob, _) = db
        .create_user_first_launch("bob".to_string(), Database::generate_device_id())
        .unwrap();
    let (charlie, _) = db
        .create_user_first_launch("charlie".to_string(), Database::generate_device_id())
        .unwrap();

    // Alice interacts with Bob
    db.update_recent_contact(alice.id, bob.id).unwrap();

    // Wait a bit then interact with Charlie
    std::thread::sleep(std::time::Duration::from_millis(10));
    db.update_recent_contact(alice.id, charlie.id).unwrap();

    // Get recent contacts - Charlie should be first (most recent)
    let contacts = db.get_recent_contacts(alice.id, Some(10)).unwrap();
    assert_eq!(contacts.len(), 2);
    assert_eq!(
        contacts[0].id, charlie.id,
        "Most recent contact should be first"
    );
    assert_eq!(contacts[1].id, bob.id);

    // Interact with Bob again
    std::thread::sleep(std::time::Duration::from_millis(10));
    db.update_recent_contact(alice.id, bob.id).unwrap();

    // Now Bob should be first
    let contacts = db.get_recent_contacts(alice.id, Some(10)).unwrap();
    assert_eq!(contacts[0].id, bob.id, "Bob should now be most recent");
}

#[test]
fn test_friend_search() {
    let temp_dir = TempDir::new().unwrap();
    let db = Database::new(&temp_dir.path().join("test.db").to_string_lossy()).unwrap();

    let (alice, _) = db
        .create_user_first_launch("alice".to_string(), Database::generate_device_id())
        .unwrap();
    let (bob, _) = db
        .create_user_first_launch("bob".to_string(), Database::generate_device_id())
        .unwrap();
    let (charlie, _) = db
        .create_user_first_launch("charlie".to_string(), Database::generate_device_id())
        .unwrap();

    // Alice is friends with Bob and Charlie
    db.add_friend(alice.id, bob.id).unwrap();
    db.add_friend(bob.id, alice.id).unwrap();
    db.add_friend(alice.id, charlie.id).unwrap();
    db.add_friend(charlie.id, alice.id).unwrap();

    // Mark friendships as accepted
    db.conn
        .lock()
        .unwrap()
        .execute("UPDATE p2p_connections SET status = 'accepted'", [])
        .unwrap();

    // Search for "bob" - should find Bob
    let results = db.search_friends(alice.id, "bob").unwrap();
    assert_eq!(results.len(), 1);
    assert_eq!(results[0].display_name, "bob");

    // Search for "b" - should find Bob only (Charlie doesn't have 'b')
    let results = db.search_friends(alice.id, "b").unwrap();
    assert_eq!(results.len(), 1);

    // Search for "li" - should find Alice... wait, we're searching Alice's friends
    // so it should find Charlie (char"li"e)
    let results = db.search_friends(alice.id, "li").unwrap();
    assert_eq!(results.len(), 1);
    assert_eq!(results[0].display_name, "charlie");

    // Search for non-existent name
    let results = db.search_friends(alice.id, "xyz").unwrap();
    assert_eq!(results.len(), 0);
}

#[test]
fn test_prevent_duplicate_friendships() {
    let temp_dir = TempDir::new().unwrap();
    let db = Database::new(&temp_dir.path().join("test.db").to_string_lossy()).unwrap();

    let (alice, _) = db
        .create_user_first_launch("alice".to_string(), Database::generate_device_id())
        .unwrap();
    let (bob, _) = db
        .create_user_first_launch("bob".to_string(), Database::generate_device_id())
        .unwrap();

    // First add should succeed (creates pending request)
    db.add_friend(alice.id, bob.id).unwrap();

    // Second add should fail (duplicate prevention)
    let result = db.add_friend(alice.id, bob.id);
    assert!(
        result.is_err(),
        "Second add_friend should fail as duplicate"
    );

    // Verify only one connection exists
    let conn = db.conn.lock().unwrap();
    let count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM p2p_connections WHERE user_id = ?1 AND friend_user_id = ?2",
            rusqlite::params![alice.id, bob.id],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(count, 1, "Should only have one connection entry");
}

#[test]
fn test_friend_status_management() {
    let temp_dir = TempDir::new().unwrap();
    let db = Database::new(&temp_dir.path().join("test.db").to_string_lossy()).unwrap();

    let (alice, _) = db
        .create_user_first_launch("alice".to_string(), Database::generate_device_id())
        .unwrap();
    let (bob, _) = db
        .create_user_first_launch("bob".to_string(), Database::generate_device_id())
        .unwrap();

    // Add friend (starts as 'pending')
    db.add_friend(alice.id, bob.id).unwrap();

    // Check initial status
    let conn = db.conn.lock().unwrap();
    let status: String = conn
        .query_row(
            "SELECT status FROM p2p_connections WHERE user_id = ?1 AND friend_user_id = ?2",
            rusqlite::params![alice.id, bob.id],
            |row| row.get(0),
        )
        .unwrap();
    drop(conn);

    assert_eq!(status, "pending");

    // Accept friendship
    let conn = db.conn.lock().unwrap();
    conn.execute(
        "UPDATE p2p_connections SET status = 'accepted' WHERE user_id = ?1 AND friend_user_id = ?2",
        rusqlite::params![alice.id, bob.id],
    )
    .unwrap();
    drop(conn);

    // Verify status changed
    let conn = db.conn.lock().unwrap();
    let new_status: String = conn
        .query_row(
            "SELECT status FROM p2p_connections WHERE user_id = ?1 AND friend_user_id = ?2",
            rusqlite::params![alice.id, bob.id],
            |row| row.get(0),
        )
        .unwrap();
    drop(conn);

    assert_eq!(new_status, "accepted");
}

#[test]
fn test_cannot_add_self_as_friend() {
    let temp_dir = TempDir::new().unwrap();
    let db = Database::new(&temp_dir.path().join("test.db").to_string_lossy()).unwrap();

    let (user, _) = db
        .create_user_first_launch("alice".to_string(), Database::generate_device_id())
        .unwrap();

    // Try to add self as friend
    let result = db.add_friend(user.id, user.id);

    // Should fail or be handled gracefully
    if result.is_ok() {
        let friends = db.get_friends(user.id).unwrap();
        let has_self = friends.iter().any(|f| f.id == user.id);
        assert!(
            !has_self,
            "User should not appear in their own friends list"
        );
    }
}

#[test]
fn test_discovery_lookup_includes_pending_friend_requests() {
    // The discovery loop and startup bootstrap dial whatever
    // get_all_friend_peer_addresses returns. Outgoing PENDING requests must be
    // in there: a sealed FriendRequest is fire-and-forget gossip, so if the
    // scanned peer was unreachable at scan time, re-dialing their stored node
    // is the only path that gets the request (from the outbox) to them again.
    let temp_dir = TempDir::new().unwrap();
    let db = Database::new(&temp_dir.path().join("test.db").to_string_lossy()).unwrap();

    let (alice, _) = db
        .create_user_first_launch("alice".to_string(), Database::generate_device_id())
        .unwrap();
    let (bob, _) = db
        .create_user_first_launch("bob".to_string(), Database::generate_device_id())
        .unwrap();

    // Alice scans Bob's QR: pending outgoing request + stored node address
    let conn = db.add_friend(alice.id, bob.id).unwrap();
    assert_eq!(conn.status, "pending");
    let node_id = "a1b2c3d4e5f60718293a4b5c6d7e8f90123456789012345678901234567890abcd";
    db.save_friend_peer_address(alice.id, bob.id, node_id, "")
        .unwrap();

    let addrs = db.get_all_friend_peer_addresses(alice.id).unwrap();
    assert!(
        addrs.iter().any(|(n, _)| n == node_id),
        "Pending friend's node must be dialable by discovery (got {:?})",
        addrs
    );

    // Accepting keeps it dialable
    db.accept_friend_request(alice.id, bob.id).unwrap();
    let addrs = db.get_all_friend_peer_addresses(alice.id).unwrap();
    assert!(
        addrs.iter().any(|(n, _)| n == node_id),
        "Accepted friend's node must stay dialable"
    );

    // A cancelled request removes the row, and with it the dial target
    let (carol, _) = db
        .create_user_first_launch("carol".to_string(), Database::generate_device_id())
        .unwrap();
    db.add_friend(alice.id, carol.id).unwrap();
    let carol_node = "0badc0ffee0ddf00d5e1f7a7e13371c0de1f00d5e1f7a7e13371c0de1f00d5e1";
    db.save_friend_peer_address(alice.id, carol.id, carol_node, "")
        .unwrap();
    assert!(db
        .get_all_friend_peer_addresses(alice.id)
        .unwrap()
        .iter()
        .any(|(n, _)| n == carol_node));

    db.cancel_friend_request(alice.id, carol.id).unwrap();
    let addrs = db.get_all_friend_peer_addresses(alice.id).unwrap();
    assert!(
        !addrs.iter().any(|(n, _)| n == carol_node),
        "Cancelled request must stop being dialable"
    );
}

#[test]
fn test_resend_queries_bind_typed_uuids() {
    // Both FRIEND-RESEND loops in iroh_network drive themselves from these
    // two queries. The id columns in p2p_connections are 16-byte BLOBs: a
    // TEXT binding (user_id.to_string()) compares unequal to every stored
    // row, and reading those columns as String errors out - so with either
    // mistake both resend loops report "nothing to resend" forever, which is
    // exactly how a queued FriendRequest stayed invisible on the receiver.
    // One database per phone, like two real devices.
    let alice_dir = TempDir::new().unwrap();
    let alice_db = Database::new(&alice_dir.path().join("a.db").to_string_lossy()).unwrap();
    let (alice, _) = alice_db
        .create_user_first_launch("alice".to_string(), Database::generate_device_id())
        .unwrap();

    let bob_dir = TempDir::new().unwrap();
    let bob_db = Database::new(&bob_dir.path().join("b.db").to_string_lossy()).unwrap();
    let (bob, _) = bob_db
        .create_user_first_launch("bob".to_string(), Database::generate_device_id())
        .unwrap();

    // Alice scans Bob's invite: her phone records an OUTGOING pending request
    alice_db
        .sync_peer_user(
            &bob.display_name,
            &bob.public_key.clone().unwrap(),
            &bob.encryption_public_key.clone().unwrap(),
        )
        .unwrap();
    alice_db.add_friend(alice.id, bob.id).unwrap();
    let outgoing = alice_db.get_pending_outgoing_connections(alice.id).unwrap();
    assert_eq!(
        outgoing.len(),
        1,
        "Alice's pending outgoing request must be found"
    );
    assert_eq!(outgoing[0].0, bob.id);
    assert_eq!(Some(outgoing[0].1.clone()), bob.public_key);

    // Bob's phone receives the sealed FriendRequest
    let peer = FriendHandshakePeer {
        public_key: alice.public_key.clone().unwrap(),
        encryption_public_key: alice.encryption_public_key.clone().unwrap(),
        display_name: alice.display_name.clone(),
        node_id: "a1b2c3d4e5f60718293a4b5c6d7e8f90123456789012345678901234567890abcd".to_string(),
        relay_url: "https://relay.example/".to_string(),
    };
    assert_eq!(
        bob_db.apply_incoming_friend_request(bob.id, &peer).unwrap(),
        FriendHandshakeOutcome::NewIncomingRequest
    );

    // On Bob's side the request is incoming, not outgoing - the resend loop
    // for OUR requests must not claim it
    assert!(bob_db
        .get_pending_outgoing_connections(bob.id)
        .unwrap()
        .is_empty());
    assert!(bob_db
        .get_accepted_incoming_connections(bob.id)
        .unwrap()
        .is_empty());

    // Bob accepts: he now has an ACCEPTED connection the peer initiated, and
    // that is what the FriendAccepted resend loop must find
    bob_db.accept_friend_request(bob.id, alice.id).unwrap();
    let incoming = bob_db.get_accepted_incoming_connections(bob.id).unwrap();
    assert_eq!(
        incoming.len(),
        1,
        "Bob's accepted incoming connection must be found"
    );
    assert_eq!(incoming[0].0, alice.id);
    assert_eq!(Some(incoming[0].1.clone()), alice.public_key);

    // Alice's request left the pending phase when the acceptance landed; her
    // own row is self-initiated, so neither loop has work for her
    alice_db
        .apply_friend_accepted(alice.id, &{
            let mut p = peer.clone();
            p.public_key = bob.public_key.clone().unwrap();
            p.encryption_public_key = bob.encryption_public_key.clone().unwrap();
            p.display_name = bob.display_name.clone();
            p
        })
        .unwrap();
    assert!(alice_db
        .get_pending_outgoing_connections(alice.id)
        .unwrap()
        .is_empty());
    assert!(alice_db
        .get_accepted_incoming_connections(alice.id)
        .unwrap()
        .is_empty());
}
