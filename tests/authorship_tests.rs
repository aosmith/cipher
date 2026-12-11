// Author signatures end to end at the storage layer, with one database per
// phone. Content is signed on the author's phone when it is created; the
// receiving phone only stores it if the signature verifies against the
// identity key it already holds for the author. The author's signed
// posted_at is what is kept and shown, never the receiving phone's clock.

use app::crypto::{Authored, Authorship};
use app::database::is_authorship_rejection;
use app::types::SqliteUuid;
use app::{Database, User};
use tempfile::TempDir;

struct Phone {
    db: Database,
    me: User,
    _dir: TempDir,
}

impl Phone {
    fn new(name: &str) -> Self {
        let dir = TempDir::new().unwrap();
        let db = Database::new(&dir.path().join("cipher.db").to_string_lossy()).unwrap();
        let (me, _) = db
            .create_user_first_launch(name.to_string(), Database::generate_device_id())
            .unwrap();
        Phone { db, me, _dir: dir }
    }

    /// Learn `other`'s identity keys, as the invite/handshake does.
    fn knows(&self, other: &Phone) -> SqliteUuid {
        self.db
            .sync_peer_user(
                &other.me.display_name,
                other.me.public_key.as_deref().unwrap(),
                other.me.encryption_public_key.as_deref().unwrap(),
            )
            .unwrap()
            .id
    }

    fn sign(&self, posted_at: i64, item: &Authored) -> Authorship {
        Authorship::sign(
            self.me.private_key.as_deref().unwrap(),
            self.me.public_key.as_deref().unwrap(),
            posted_at,
            item,
        )
        .unwrap()
    }
}

fn post_item<'a>(id: &'a str, content: &'a str) -> Authored<'a> {
    Authored::Post {
        post_id: id,
        content,
    }
}

#[test]
fn post_signed_at_creation_is_accepted_with_the_authors_posted_at() {
    let alice = Phone::new("alice");
    let bob = Phone::new("bob");
    bob.knows(&alice);

    // Alice's phone signs the post when she creates it
    let post = alice.db.create_post(alice.me.id, "hello", false).unwrap();
    let authorship = Authorship {
        author_public_key: alice.me.public_key.clone().unwrap(),
        posted_at: post.posted_at,
        signature: post.author_signature.clone().unwrap(),
    };
    assert!(authorship.verifies(&post_item(&post.id.to_string(), "hello")));

    // Bob stores it; it keeps Alice's posted_at, whatever Bob's clock says
    let stored = bob
        .db
        .create_post_with_id(post.id, "hello", false, &authorship)
        .unwrap();
    assert_eq!(stored.user_id, alice.me.id);
    let feed = bob.db.get_shared_post(post.id).unwrap().unwrap();
    assert_eq!(feed.posted_at, post.posted_at);
    assert_eq!(feed.author_signature, post.author_signature);
}

#[test]
fn forged_tampered_or_unknown_author_posts_are_rejected() {
    let alice = Phone::new("alice");
    let bob = Phone::new("bob");
    let mallory = Phone::new("mallory");
    bob.knows(&alice);
    bob.knows(&mallory);

    let id = SqliteUuid::new();
    let genuine = alice.sign(1_000, &post_item(&id.to_string(), "real"));

    // Content changed after signing
    let err = bob
        .db
        .create_post_with_id(id, "fake", false, &genuine)
        .unwrap_err();
    assert!(is_authorship_rejection(&err));

    // Timestamp moved after signing
    let moved = Authorship {
        posted_at: 2_000,
        ..genuine.clone()
    };
    assert!(is_authorship_rejection(
        &bob.db
            .create_post_with_id(id, "real", false, &moved)
            .unwrap_err()
    ));

    // Mallory signs a post but claims Alice wrote it
    let forged = Authorship {
        author_public_key: alice.me.public_key.clone().unwrap(),
        ..mallory.sign(1_000, &post_item(&id.to_string(), "real"))
    };
    assert!(is_authorship_rejection(
        &bob.db
            .create_post_with_id(id, "real", false, &forged)
            .unwrap_err()
    ));

    // A correctly signed post by someone Bob has never met
    let stranger = Phone::new("stranger");
    let unknown = stranger.sign(1_000, &post_item(&id.to_string(), "hi"));
    assert!(is_authorship_rejection(
        &bob.db
            .create_post_with_id(id, "hi", false, &unknown)
            .unwrap_err()
    ));

    assert!(
        bob.db.get_shared_post(id).unwrap().is_none(),
        "nothing stored"
    );
    // ...while the genuine one is accepted
    bob.db
        .create_post_with_id(id, "real", false, &genuine)
        .unwrap();
}

#[test]
fn comments_and_reactions_verify_and_nobody_can_retract_anothers_reaction() {
    let alice = Phone::new("alice");
    let bob = Phone::new("bob");
    bob.knows(&alice);
    let mallory = Phone::new("mallory");
    bob.knows(&mallory);

    // A post on Bob's phone for them to land on
    let post = bob.db.create_post(bob.me.id, "bob's post", false).unwrap();
    let pid = post.id.to_string();

    // Alice's comment, signed on her phone
    let comment_id = SqliteUuid::new();
    let comment = alice.sign(
        5_000,
        &Authored::Comment {
            comment_id: &comment_id.to_string(),
            post_id: &pid,
            parent_comment_id: None,
            content: "nice",
        },
    );
    assert!(bob
        .db
        .store_authored_comment(comment_id, post.id, "nice", None, &comment)
        .unwrap());
    assert!(
        !bob.db
            .store_authored_comment(comment_id, post.id, "nice", None, &comment)
            .unwrap(),
        "redelivery is a no-op"
    );
    let stored = bob.db.get_post_comments(post.id).unwrap();
    assert_eq!(stored[0].posted_at, 5_000);
    assert!(
        is_authorship_rejection(
            &bob.db
                .store_authored_comment(SqliteUuid::new(), post.id, "nice", None, &comment)
                .unwrap_err()
        ),
        "a signature cannot be moved to another comment"
    );

    // Alice reacts; her signed posted_at is kept for the reaction too
    let add = alice.sign(
        6_000,
        &Authored::Reaction {
            post_id: &pid,
            emoji: "❤️",
            action: "add",
        },
    );
    bob.db
        .apply_authored_reaction(post.id, "❤️", "add", &add)
        .unwrap();
    let reactions = bob.db.get_post_reactions(post.id).unwrap();
    assert_eq!(reactions.len(), 1);
    assert_eq!(reactions[0].posted_at, 6_000);

    // Mallory tries to retract Alice's reaction: rejected, reaction stays
    let forged_remove = Authorship {
        author_public_key: alice.me.public_key.clone().unwrap(),
        ..mallory.sign(
            7_000,
            &Authored::Reaction {
                post_id: &pid,
                emoji: "❤️",
                action: "remove",
            },
        )
    };
    assert!(is_authorship_rejection(
        &bob.db
            .apply_authored_reaction(post.id, "❤️", "remove", &forged_remove)
            .unwrap_err()
    ));
    // A signed "add" cannot be replayed as a "remove" either
    assert!(is_authorship_rejection(
        &bob.db
            .apply_authored_reaction(post.id, "❤️", "remove", &add)
            .unwrap_err()
    ));
    assert_eq!(bob.db.get_post_reactions(post.id).unwrap().len(), 1);

    // Alice's own signed removal works
    let remove = alice.sign(
        8_000,
        &Authored::Reaction {
            post_id: &pid,
            emoji: "❤️",
            action: "remove",
        },
    );
    bob.db
        .apply_authored_reaction(post.id, "❤️", "remove", &remove)
        .unwrap();
    assert!(bob.db.get_post_reactions(post.id).unwrap().is_empty());
}

#[test]
fn direct_message_keeps_the_authors_posted_at_and_recipient() {
    let alice = Phone::new("alice");
    let bob = Phone::new("bob");
    let bob_on_alice = alice.knows(&bob);
    bob.knows(&alice);

    // Alice writes to Bob; her phone signs it at creation
    let sent = alice
        .db
        .send_encrypted_message(alice.me.id, bob_on_alice, "hi bob", None)
        .unwrap();
    let (recipient_key, thread_id, authorship) = alice.db.get_message_for_send(sent.id).unwrap();
    assert_eq!(recipient_key, bob.me.public_key.clone().unwrap());
    assert_eq!(authorship.posted_at, sent.posted_at);

    // Bob stores it from the wire
    assert!(bob
        .db
        .store_received_message(sent.id, "hi bob", thread_id, &recipient_key, &authorship)
        .unwrap());
    let msgs = bob.db.get_messages_for_user(bob.me.id).unwrap();
    assert_eq!(msgs.len(), 1);
    assert_eq!(msgs[0].sender_id, alice.me.id);
    assert_eq!(msgs[0].posted_at, sent.posted_at);

    // Altered text, or the same signature re-addressed, is rejected
    assert!(is_authorship_rejection(
        &bob.db
            .store_received_message(
                SqliteUuid::new(),
                "hi bob",
                None,
                &recipient_key,
                &authorship
            )
            .unwrap_err()
    ));
    assert!(is_authorship_rejection(
        &bob.db
            .store_received_message(sent.id, "hi rob", None, &recipient_key, &authorship)
            .unwrap_err()
    ));
}

#[test]
fn a_friends_new_reaction_on_my_post_alerts_me_once() {
    let alice = Phone::new("alice");
    let bob = Phone::new("bob");
    bob.knows(&alice);

    let post = bob.db.create_post(bob.me.id, "bob's post", false).unwrap();
    let add = alice.sign(
        9_000,
        &Authored::Reaction {
            post_id: &post.id.to_string(),
            emoji: "👍",
            action: "add",
        },
    );

    // New on this device the first time; every re-delivery is not
    assert!(bob
        .db
        .apply_authored_reaction(post.id, "👍", "add", &add)
        .unwrap());
    assert!(!bob
        .db
        .apply_authored_reaction(post.id, "👍", "add", &add)
        .unwrap());

    let alert = bob
        .db
        .notify_reaction_on_own_post(bob.me.id, post.id, alice.me.id, "👍")
        .unwrap()
        .expect("a friend's reaction on my post alerts me");
    assert_eq!(alert.notification_type, "post_reaction");
    assert_eq!(alert.title, "alice reacted 👍 to your post");
    assert_eq!(bob.db.get_unread_notification_count(bob.me.id).unwrap(), 1);

    // Reacting to my own post, or a reaction on someone else's post: no alert
    assert!(bob
        .db
        .notify_reaction_on_own_post(bob.me.id, post.id, bob.me.id, "👍")
        .unwrap()
        .is_none());
    let alices_post_on_bob = SqliteUuid::new();
    assert!(bob
        .db
        .notify_reaction_on_own_post(bob.me.id, alices_post_on_bob, alice.me.id, "👍")
        .unwrap()
        .is_none());
}

#[test]
fn profile_pictures_are_signed_newest_wins_and_junk_is_refused() {
    let alice = Phone::new("alice");
    let bob = Phone::new("bob");
    let mallory = Phone::new("mallory");
    bob.knows(&alice);
    bob.knows(&mallory);
    let alice_on_bob = SqliteUuid::from_public_key(alice.me.public_key.as_deref().unwrap());
    let picture_on_bob = |db: &Database| {
        db.find_user_by_id(alice_on_bob)
            .unwrap()
            .unwrap()
            .profile_picture
    };

    // Alice sets a picture on her phone; it is signed there
    let pic = "data:image/jpeg;base64,/9j/4AAQSkZJRgABAQ==";
    alice.db.set_own_profile_picture(alice.me.id, pic).unwrap();
    let (data, auth) = alice.db.own_profile_picture(alice.me.id).unwrap().unwrap();
    assert_eq!(data, pic);

    // Bob stores it, once
    assert!(bob.db.apply_profile_picture(&data, &auth).unwrap());
    assert!(!bob.db.apply_profile_picture(&data, &auth).unwrap());
    assert_eq!(picture_on_bob(&bob.db).as_deref(), Some(pic));

    // An older (replayed) picture can't replace the newer one
    let older = alice.sign(
        auth.posted_at - 1,
        &Authored::ProfilePicture {
            data_url: "data:image/png;base64,AAAA",
        },
    );
    assert!(!bob
        .db
        .apply_profile_picture("data:image/png;base64,AAAA", &older)
        .unwrap());
    assert_eq!(picture_on_bob(&bob.db).as_deref(), Some(pic));

    // Mallory can't set Alice's picture
    let forged = Authorship {
        author_public_key: alice.me.public_key.clone().unwrap(),
        ..mallory.sign(
            auth.posted_at + 10,
            &Authored::ProfilePicture {
                data_url: "data:image/png;base64,BBBB",
            },
        )
    };
    assert!(is_authorship_rejection(
        &bob.db
            .apply_profile_picture("data:image/png;base64,BBBB", &forged)
            .unwrap_err()
    ));

    // Only small base64 JPEG/PNG/WebP data URLs are accepted
    for junk in [
        "https://example.com/a.png".to_string(),
        "data:image/svg+xml;base64,PHN2Zz4=".to_string(),
        "data:image/png;base64,<script>".to_string(),
        format!("data:image/png;base64,{}", "A".repeat(100 * 1024)),
    ] {
        assert!(alice
            .db
            .set_own_profile_picture(alice.me.id, &junk)
            .is_err());
    }

    // Removing it is a newer signed statement too
    std::thread::sleep(std::time::Duration::from_millis(5));
    alice.db.set_own_profile_picture(alice.me.id, "").unwrap();
    let (removed, removal) = alice.db.own_profile_picture(alice.me.id).unwrap().unwrap();
    assert_eq!(removed, "");
    assert!(bob.db.apply_profile_picture(&removed, &removal).unwrap());
    assert_eq!(picture_on_bob(&bob.db), None);
}
