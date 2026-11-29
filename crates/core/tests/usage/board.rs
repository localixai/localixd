//! A window's reset: one due moment while someone watches, the figure `stale` past it and the
//! watchers told; nothing armed with no watcher (E5).

use serde_json::{Value, json};

use crate::rig::{Rig, WALL_MS, word};

/// `alpha`'s entry as listed now.
fn alpha(rig: &mut Rig, me: localixd_core::ConnId) -> Value {
    rig.call(me, "_ai.localix/usage/list", json!({}))["usage"][0].clone()
}

/// A turn of the session in `alpha` saying `meta`.
fn say(rig: &mut Rig, me: localixd_core::ConnId, session: &Value, meta: Value) {
    rig.turn(me, session, Some(meta), None);
}

#[test]
fn a_reset_is_one_due_moment_while_someone_watches_and_told_as_stale_when_it_comes() {
    let mut rig = Rig::new();
    let me = rig.owner();
    rig.call(me, "_ai.localix/usage/watch", json!({}));
    let resets = WALL_MS / 1_000 + 90;
    let session = rig.new_session(me);
    say(&mut rig, me, &session, word("short", 0.4, Some(resets)));
    assert_eq!(rig.told(me).len(), 1);
    assert_eq!(
        rig.next_due(),
        Some(90_000),
        "the reset is the one moment armed"
    );
    rig.advance(89_999);
    assert_eq!(rig.told(me), Vec::<Value>::new());
    rig.advance(1);
    let told = rig.told(me);
    assert_eq!(told.len(), 1, "told once at the reset");
    assert_eq!(told[0]["stale"], json!(true));
    assert_eq!(alpha(&mut rig, me)["stale"], json!(true));
    assert_eq!(rig.next_due(), None, "no reset left to come");
}

#[test]
fn no_watcher_arms_nothing_and_the_first_watcher_arms_the_nearest_reset() {
    let mut rig = Rig::new();
    let me = rig.owner();
    let near = WALL_MS / 1_000 + 30;
    let session = rig.new_session(me);
    say(&mut rig, me, &session, word("short", 0.4, Some(near + 600)));
    say(&mut rig, me, &session, word("long", 0.1, Some(near)));
    assert_eq!(rig.next_due(), None, "nobody watches");
    rig.call(me, "_ai.localix/usage/watch", json!({}));
    let at = (near * 1_000 - WALL_MS) - rig.now;
    assert_eq!(rig.next_due(), Some(rig.now + at));
    rig.call(me, "_ai.localix/usage/unwatch", json!({}));
    assert_eq!(rig.next_due(), None, "the last watcher gone: nothing armed");
    rig.advance(1_000_000);
    assert_eq!(
        alpha(&mut rig, me)["stale"],
        json!(true),
        "stale is read at use"
    );
    assert!(rig.told(me).is_empty(), "nobody was told");
}
