// Friend handshake tests: what a received FriendRequest / FriendAccepted
// changes, and therefore whether the UI is told about it.
//
// Peers deliberately re-send both messages on every presence cycle so a lost
// one still lands. Each re-send used to fire the UI event again, so a phone
// kept showing "Friend request accepted" (or "New friend request received")
// over and over. Every re-send must now come back `Unchanged` - or, for a
// FriendRequest from someone we are already friends with, `AlreadyFriends`,
// which is also silent (the phone just re-confirms; see the restore test).
//
// Each test uses one database per phone, like two real devices.

use app::database::{FriendHandshakeOutcome, FriendHandshakePeer};
use app::types::SqliteUuid;
use app::Database;
use tempfile::TempDir;

use FriendHandshakeOutcome::{AlreadyFriends, NewIncomingRequest, NewlyAccepted, Unchanged};

/// Number of times each message is re-sent in the tests below.
const RESENDS: usize = 5;

struct Phone {
    db: Database,
    id: SqliteUuid,
    public_key: String,
    encryption_public_key: String,
    name: String,
    recovery_phrase: String,
    _dir: TempDir,
}

impl Phone {
    fn new(name: &str) -> Self {
        let dir = TempDir::new().unwrap();
        let db = Database::new(&dir.path().join("cipher.db").to_string_lossy()).unwrap();
        let (user, recovery_phrase) = db
            .create_user_first_launch(name.to_string(), Database::generate_device_id())
            .unwrap();
        Phone {
            recovery_phrase,
            id: user.id,
            public_key: user.public_key.unwrap(),
            encryption_public_key: user.encryption_public_key.unwrap(),
            name: name.to_string(),
            db,
            _dir: dir,
        }
    }

    /// What this phone puts in the FriendRequest / FriendAccepted it sends.
    fn as_peer(&self) -> FriendHandshakePeer {
        FriendHandshakePeer {
            public_key: self.public_key.clone(),
            encryption_public_key: self.encryption_public_key.clone(),
            display_name: self.name.clone(),
            node_id: format!("node-{}", self.name),
            relay_url: "https://relay.example".to_string(),
        }
    }

    /// The id this phone stores for `other` (derived from their public key).
    fn id_of(&self, other: &Phone) -> SqliteUuid {
        SqliteUuid::from_public_key(&other.public_key)
    }

    /// Scan `other`'s invite: store them and record our outgoing request.
    fn send_request_to(&self, other: &Phone) {
        self.db
            .sync_peer_user(&other.name, &other.public_key, &other.encryption_public_key)
            .unwrap();
        self.db.add_friend(self.id, self.id_of(other)).unwrap();
    }

    fn receive_request_from(&self, other: &Phone) -> FriendHandshakeOutcome {
        self.db
            .apply_incoming_friend_request(self.id, &other.as_peer())
            .unwrap()
    }

    fn receive_accepted_from(&self, other: &Phone) -> FriendHandshakeOutcome {
        self.db
            .apply_friend_accepted(self.id, &other.as_peer())
            .unwrap()
    }

    fn is_friends_with(&self, other: &Phone) -> bool {
        self.db.are_friends(self.id, self.id_of(other)).unwrap()
    }
}

#[test]
fn resent_friend_accepted_only_notifies_once() {
    let alice = Phone::new("alice");
    let bob = Phone::new("bob");

    // Alice scans Bob; Bob gets the request and taps accept.
    alice.send_request_to(&bob);
    assert_eq!(bob.receive_request_from(&alice), NewIncomingRequest);
    bob.db
        .accept_friend_request(bob.id, bob.id_of(&alice))
        .unwrap();

    // Bob's FriendAccepted reaches Alice: that is news, exactly once.
    assert_eq!(alice.receive_accepted_from(&bob), NewlyAccepted);
    assert!(alice.is_friends_with(&bob));

    // Bob keeps re-sending it every presence cycle: nothing new to show.
    for _ in 0..RESENDS {
        assert_eq!(alice.receive_accepted_from(&bob), Unchanged);
    }
    assert!(alice.is_friends_with(&bob));
}

#[test]
fn resent_friend_request_only_notifies_once() {
    let alice = Phone::new("alice");
    let bob = Phone::new("bob");

    alice.send_request_to(&bob);
    assert_eq!(bob.receive_request_from(&alice), NewIncomingRequest);

    // Alice re-sends while Bob hasn't answered yet.
    for _ in 0..RESENDS {
        assert_eq!(bob.receive_request_from(&alice), Unchanged);
    }
    assert!(
        !bob.is_friends_with(&alice),
        "a re-send must not accept for Bob"
    );
    assert_eq!(bob.db.get_pending_friend_requests(bob.id).unwrap().len(), 1);

    // ...and after Bob accepts, a late re-send is still not a new request.
    bob.db
        .accept_friend_request(bob.id, bob.id_of(&alice))
        .unwrap();
    assert_eq!(bob.receive_request_from(&alice), AlreadyFriends);
    assert!(bob.is_friends_with(&alice));
}

#[test]
fn crossed_requests_become_friends_once_each() {
    let alice = Phone::new("alice");
    let bob = Phone::new("bob");

    // Both people scan each other before either request arrives.
    alice.send_request_to(&bob);
    bob.send_request_to(&alice);

    // Each side sees the other's request as acceptance of its own: one
    // "accepted" each, never a "new request".
    assert_eq!(bob.receive_request_from(&alice), NewlyAccepted);
    assert_eq!(alice.receive_request_from(&bob), NewlyAccepted);
    assert!(alice.is_friends_with(&bob));
    assert!(bob.is_friends_with(&alice));

    // Any re-sent request or acceptance afterwards is silent on both phones.
    for _ in 0..RESENDS {
        assert_eq!(alice.receive_request_from(&bob), AlreadyFriends);
        assert_eq!(bob.receive_request_from(&alice), AlreadyFriends);
        assert_eq!(alice.receive_accepted_from(&bob), Unchanged);
        assert_eq!(bob.receive_accepted_from(&alice), Unchanged);
    }
}

#[test]
fn unsolicited_friend_accepted_is_a_request_not_a_friendship() {
    let alice = Phone::new("alice");
    let mallory = Phone::new("mallory");

    // Mallory never got a request from Alice but claims to accept one.
    assert_eq!(alice.receive_accepted_from(&mallory), NewIncomingRequest);
    assert!(!alice.is_friends_with(&mallory));

    // Repeating it neither promotes it nor re-notifies.
    for _ in 0..RESENDS {
        assert_eq!(alice.receive_accepted_from(&mallory), Unchanged);
    }
    assert!(!alice.is_friends_with(&mallory));
    assert_eq!(
        alice
            .db
            .get_pending_friend_requests(alice.id)
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn sender_cannot_accept_their_own_request() {
    let alice = Phone::new("alice");
    let bob = Phone::new("bob");

    // Alice's request is waiting for Bob; Alice then also sends FriendAccepted.
    alice.send_request_to(&bob);
    assert_eq!(bob.receive_request_from(&alice), NewIncomingRequest);
    assert_eq!(bob.receive_accepted_from(&alice), Unchanged);
    assert!(
        !bob.is_friends_with(&alice),
        "only Bob may accept Alice's request"
    );
}

#[test]
fn restored_friend_can_add_us_again_and_gets_their_content_back() {
    use app::crypto::Authored;

    // Alice and Bob are friends; Alice posts and they exchange DMs.
    let alice = Phone::new("alice");
    let bob = Phone::new("bob");
    alice.send_request_to(&bob);
    bob.receive_request_from(&alice);
    bob.db
        .accept_friend_request(bob.id, bob.id_of(&alice))
        .unwrap();
    assert_eq!(alice.receive_accepted_from(&bob), NewlyAccepted);

    let post = alice
        .db
        .create_post(alice.id, "alice's post", false)
        .unwrap();
    let post_auth = app::crypto::Authorship {
        author_public_key: alice.public_key.clone(),
        posted_at: post.posted_at,
        signature: post.author_signature.clone().unwrap(),
    };
    bob.db
        .create_post_with_id(post.id, "alice's post", false, &post_auth)
        .unwrap();
    let to_bob = alice
        .db
        .send_encrypted_message(alice.id, alice.id_of(&bob), "hi bob", None)
        .unwrap();
    let (bob_key, thread, dm_auth) = alice.db.get_message_for_send(to_bob.id).unwrap();
    bob.db
        .store_received_message(to_bob.id, "hi bob", thread, &bob_key, &dm_auth)
        .unwrap();

    // Bob knows a rotating pre-key for Alice
    bob.db
        .set_friend_prekey(&alice.public_key, "alice-old-prekey", 1_000)
        .unwrap();

    // Alice loses her phone and restores from her recovery phrase on a new
    // one: same identity, empty database.
    let restored_dir = TempDir::new().unwrap();
    let restored_db =
        Database::new(&restored_dir.path().join("cipher.db").to_string_lossy()).unwrap();
    let restored_user = restored_db
        .restore_user_from_recovery_phrase(
            "alice".to_string(),
            alice.recovery_phrase.clone(),
            Database::generate_device_id(),
        )
        .unwrap();
    assert_eq!(
        restored_user.public_key.as_deref(),
        Some(alice.public_key.as_str())
    );
    let alice2 = Phone {
        db: restored_db,
        id: restored_user.id,
        public_key: alice.public_key.clone(),
        encryption_public_key: alice.encryption_public_key.clone(),
        name: "alice".to_string(),
        recovery_phrase: alice.recovery_phrase.clone(),
        _dir: restored_dir,
    };

    // Restored Alice scans Bob's invite. Bob already has her as a friend:
    // no pop-up, but he re-confirms - and stops sealing to her dead pre-key.
    alice2.send_request_to(&bob);
    assert_eq!(bob.receive_request_from(&alice2), AlreadyFriends);
    let seal_to = bob
        .db
        .best_recipient_key_for_user(bob.id_of(&alice))
        .unwrap();
    assert_eq!(
        seal_to.as_deref(),
        Some(alice.encryption_public_key.as_str())
    );

    // Bob's re-confirmation promotes her pending request
    assert_eq!(alice2.receive_accepted_from(&bob), NewlyAccepted);
    assert!(alice2.is_friends_with(&bob));

    // Alice2 holds nothing she wrote, so she asks from 0; Bob hands back her
    // post and their conversation with the original signatures, and her new
    // phone verifies them against her own (restored) identity key.
    assert_eq!(alice2.db.newest_own_authored_at(alice2.id).unwrap(), None);
    let her_posts = bob
        .db
        .get_authored_posts_since(bob.id_of(&alice), 0, 200)
        .unwrap();
    assert_eq!(her_posts.len(), 1);
    for (id, content, authorship) in &her_posts {
        assert!(authorship.verifies(&Authored::Post {
            post_id: &id.to_string(),
            content,
        }));
        alice2
            .db
            .create_post_with_id(*id, content, false, authorship)
            .unwrap();
    }
    let restored_post = alice2.db.get_shared_post(post.id).unwrap().unwrap();
    assert_eq!(restored_post.user_id, alice2.id);
    assert_eq!(restored_post.posted_at, post.posted_at);

    let conversation = bob
        .db
        .get_conversation_since(bob.id, bob.id_of(&alice), 0, 500)
        .unwrap();
    assert_eq!(conversation.len(), 1);
    assert_eq!(conversation[0].authorship, dm_auth);
    // Bob decrypts what Alice wrote to him (stored to his key) and hands the
    // plaintext back; Alice's new phone verifies her own signature on it
    let bob_secret = bob
        .db
        .get_user_encryption_private_key(bob.id)
        .unwrap()
        .unwrap();
    let plaintext =
        Database::decrypt_message(&conversation[0].at_rest_content, "", &bob_secret).unwrap();
    assert_eq!(plaintext, "hi bob");
    assert!(alice2
        .db
        .store_received_message(
            conversation[0].id,
            &plaintext,
            conversation[0].thread_id,
            &conversation[0].recipient_public_key,
            &conversation[0].authorship,
        )
        .unwrap());
    let msgs = alice2.db.get_messages_for_user(alice2.id).unwrap();
    assert_eq!(msgs.len(), 1);
    assert_eq!(msgs[0].sender_id, alice2.id);
    assert_eq!(msgs[0].posted_at, dm_auth.posted_at);

    // Now her watermark is set, so the next request only asks for newer items
    assert!(
        alice2
            .db
            .newest_own_authored_at(alice2.id)
            .unwrap()
            .unwrap()
            >= post.posted_at
    );
}
