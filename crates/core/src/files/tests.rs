//! The files family against simple models (V1): one write of a file at a time, each answered once
//! and in the order asked; a root read first and refused as `workFolder` refuses it; each refusal
//! in its ACP code; one machine watch per root however many follow it, a change told only to a
//! follower allowed `files.read` there, a dropped root forgotten.

use localixd_contracts::access::DeviceGrant;
use localixd_contracts::acp::Error;
use localixd_contracts::ext::files::{FilesChanged, FilesErrorKind, FilesWriteResult};
use localixd_contracts::frame::{AskId, ReqId, ToClient};
use localixd_contracts::wire::SafeInt;
use serde_json::{Value, json};

use super::{Call, Files};
use crate::effect::Effect;
use crate::harnesses::Pool;
use crate::io::{FilesDone, FilesOp, FolderRead, ReadAnswer, ReadCall, WatchCall};
use crate::machine::{self, Caller, Machine, Reply};
use crate::route::{Family, Parsed};
use crate::{ConnId, World};

mod props;

fn world() -> World {
    let mut world = World::new("0".to_owned(), Pool::new(Vec::new(), None), 1, 0);
    for conn in [1, 2] {
        world.peers.open(ConnId::new(conn), DeviceGrant::owner());
        world
            .peers
            .initialized(ConnId::new(conn), crate::Speaks::Extension);
    }
    world
}

fn parsed(method: &str, params: Value) -> Call {
    match Call::parse(method, params) {
        Parsed::Mine(Ok(call)) => call,
        Parsed::Mine(Err(error)) => panic!("{method}: {error:?}"),
        Parsed::Other(_) => panic!("{method} is not the files family's"),
    }
}

fn caller(conn: u64, req: u64) -> Caller {
    Caller {
        conn: ConnId::new(conn),
        req: ReqId::new(req),
    }
}

/// Every effect since the last call, taken out of the world.
fn taken(world: &mut World) -> Vec<Effect> {
    std::mem::take(&mut world.out)
}

/// The reads of the machine among the effects, with what each waits for.
fn reads(world: &mut World, effects: &[Effect]) -> Vec<(AskId, ReadCall, machine::Waiting)> {
    effects
        .iter()
        .filter_map(|effect| {
            let Effect::Read(ask, call) = effect else {
                return None;
            };
            let waiting = world.asks.remove(ask)?.waiting;
            Some((*ask, call.clone(), waiting))
        })
        .collect()
}

fn answer(files: &mut Files, world: &mut World, waiting: machine::Waiting, reply: ReadAnswer) {
    let machine::Waiting::Files(waiting) = waiting else {
        panic!("not the files family's wait: {waiting:?}");
    };
    files.answered(world, waiting, Reply::Read(reply));
}

/// The answers clients were sent, by request.
fn answers(effects: &[Effect]) -> Vec<(u64, Result<Value, Error>)> {
    effects
        .iter()
        .filter_map(|effect| {
            let Effect::Client(_, ToClient::Answer { req, result }) = effect else {
                return None;
            };
            Some((req.get(), result.clone()))
        })
        .collect()
}

/// The request a write in flight answers.
fn sent_for(waiting: &machine::Waiting) -> u64 {
    let machine::Waiting::Files(super::Waiting::Ran { from, .. }) = waiting else {
        panic!("not a write in flight: {waiting:?}");
    };
    from.req.get()
}

fn write(path: &str, base: Option<&str>) -> Call {
    parsed(
        "_ai.localix/files/write",
        json!({ "root": "/work", "path": path, "text": "x", "base": base }),
    )
}

fn written() -> ReadAnswer {
    ReadAnswer::Files(Ok(FilesDone::Written(FilesWriteResult {
        hash: "h".to_owned(),
        size: SafeInt::try_from(1_i64).unwrap(),
        meta: None,
    })))
}

/// Runs a call through its root read (the folder real, as named) and gives the shell's call.
fn rooted(files: &mut Files, world: &mut World, from: Caller, call: Call) -> Vec<Effect> {
    files.call(world, from, call);
    let effects = taken(world);
    for (_, read, waiting) in reads(world, &effects) {
        let ReadCall::Folder(root) = read else {
            panic!("the root is read first: {read:?}");
        };
        answer(
            files,
            world,
            waiting,
            ReadAnswer::Folder(FolderRead::Real(root)),
        );
    }
    taken(world)
}

#[test]
fn a_root_that_is_no_folder_is_refused_as_work_folder_refuses_it() {
    let (mut files, mut world) = (Files::default(), world());
    let call = parsed("_ai.localix/files/list", json!({ "root": "/gone" }));
    files.call(&mut world, caller(1, 1), call);
    let effects = taken(&mut world);
    let (_, _, waiting) = reads(&mut world, &effects).remove(0);
    answer(
        &mut files,
        &mut world,
        waiting,
        ReadAnswer::Folder(FolderRead::Missing),
    );
    let (_, result) = answers(&taken(&mut world)).remove(0);
    let error = result.unwrap_err();
    assert_eq!(i32::from(error.code), -32602);
    assert_eq!(
        error.message,
        "Invalid params: no such folder on this machine"
    );
    assert_eq!(error.data, Some(json!({ "cwd": "/gone" })));
}

#[test]
fn each_refusal_is_said_in_its_code_with_its_kind() {
    let said = |kind, path: &str| super::said::files_refusal(kind, path);
    let missing = said(FilesErrorKind::Missing, "a.txt");
    assert_eq!(
        (i32::from(missing.code), missing.data),
        (-32002, Some(json!({ "uri": "a.txt" })))
    );
    let conflict = said(FilesErrorKind::Conflict, "a.txt");
    assert_eq!(i32::from(conflict.code), -32010);
    assert_eq!(
        conflict.data,
        Some(json!({ "path": "a.txt", "kind": "conflict" }))
    );
    let exists = said(FilesErrorKind::Exists, "src");
    assert_eq!(
        exists.message,
        "Invalid params: something by that name is already there"
    );
    assert_eq!(
        exists.data,
        Some(json!({ "path": "src", "kind": "exists" }))
    );
    let outside = said(FilesErrorKind::Outside, "../x");
    assert_eq!(i32::from(outside.code), -32602);
}

#[test]
fn a_write_carries_text_or_bytes_and_neither_both_nor_bad_base64_parse() {
    let given = |content: Value| {
        let mut params = json!({ "root": "/work", "path": "a.bin", "base": null });
        params
            .as_object_mut()
            .unwrap()
            .extend(content.as_object().unwrap().clone());
        Call::parse("_ai.localix/files/write", params)
    };
    let Parsed::Mine(Ok(Call::Write(p))) = given(json!({ "data": "AP8=" })) else {
        panic!("a data write parses");
    };
    assert_eq!(p.content.into_bytes(), [0, 0xff]);
    for (content, why) in [
        (json!({}), "no content"),
        (json!({ "text": "x", "data": "eA==" }), "not both"),
        (json!({ "data": "AP8" }), "multiple of 4"),
        (json!({ "data": "AP-=" }), "outside the standard alphabet"),
    ] {
        let Parsed::Mine(Err(error)) = given(content) else {
            panic!("{why}: refused");
        };
        let said = error.data.unwrap().to_string();
        assert_eq!(i32::from(error.code), -32602, "{why}");
        assert!(said.contains(why), "{why}: {said}");
    }
}

#[test]
fn a_second_write_of_a_file_waits_for_the_first() {
    let (mut files, mut world) = (Files::default(), world());
    let first = rooted(&mut files, &mut world, caller(1, 1), write("a.txt", None));
    let second = rooted(
        &mut files,
        &mut world,
        caller(1, 2),
        write("a.txt", Some("h")),
    );
    let other = rooted(&mut files, &mut world, caller(1, 3), write("b.txt", None));
    let (first, second, other) = (
        reads(&mut world, &first),
        reads(&mut world, &second),
        reads(&mut world, &other),
    );
    assert_eq!(first.len(), 1, "the first write goes");
    assert!(second.is_empty(), "the second waits behind it");
    assert_eq!(other.len(), 1, "another file's write does not wait");
    let (_, _, waiting) = first.into_iter().next().unwrap();
    answer(&mut files, &mut world, waiting, written());
    let effects = taken(&mut world);
    assert_eq!(answers(&effects).len(), 1);
    let next = reads(&mut world, &effects);
    let Some((_, ReadCall::Files(call), _)) = next.first() else {
        panic!("the second write goes once the first is over: {next:?}");
    };
    assert!(matches!(&call.op, FilesOp::Write { base: Some(base), .. } if base == "h"));
}

#[test]
fn one_watch_per_root_told_to_followers_allowed_and_gone_with_the_last() {
    let (mut files, mut world) = (Files::default(), world());
    let watch = || parsed("_ai.localix/files/watch", json!({ "root": "/work" }));
    let first = rooted(&mut files, &mut world, caller(1, 1), watch());
    let follows = |effects: &[Effect]| {
        effects
            .iter()
            .filter(|effect| matches!(effect, Effect::Watch(WatchCall::FollowFiles { .. })))
            .count()
    };
    assert_eq!(follows(&first), 1);
    assert_eq!(
        follows(&rooted(&mut files, &mut world, caller(2, 1), watch())),
        0
    );
    // The second device may read nothing any more: it is not told.
    let viewer = DeviceGrant {
        folders: Some(vec!["/elsewhere".to_owned()]),
        ..DeviceGrant::owner()
    };
    world.peers.regrant(ConnId::new(2), viewer);
    let change = FilesChanged {
        root: "/work".to_owned(),
        dirs: Some(vec![String::new()]),
        git: false,
        dropped: None,
    };
    files.watched(&mut world, &change);
    let told: Vec<ConnId> = taken(&mut world)
        .iter()
        .filter_map(|effect| {
            let Effect::Client(conn, ToClient::Notify { method, params }) = effect else {
                return None;
            };
            assert_eq!(*method, "_ai.localix/files/changed");
            assert_eq!(
                params,
                &json!({ "root": "/work", "dirs": [""], "git": false })
            );
            Some(*conn)
        })
        .collect();
    assert_eq!(told, vec![ConnId::new(1)]);
    files.closed(&mut world, ConnId::new(1));
    assert!(taken(&mut world).is_empty(), "the root is still followed");
    files.closed(&mut world, ConnId::new(2));
    let gone = taken(&mut world);
    assert!(
        matches!(gone.as_slice(), [Effect::Watch(WatchCall::UnfollowFiles { root })] if root == "/work")
    );
    assert_eq!(files.watches.roots(), 0);
}

#[test]
fn a_dropped_root_is_followed_by_nobody() {
    let (mut files, mut world) = (Files::default(), world());
    let watch = parsed("_ai.localix/files/watch", json!({ "root": "/work" }));
    rooted(&mut files, &mut world, caller(1, 1), watch);
    let dropped = FilesChanged {
        root: "/work".to_owned(),
        dirs: None,
        git: false,
        dropped: Some(true),
    };
    files.watched(&mut world, &dropped);
    assert_eq!(files.watches.roots(), 0);
    files.closed(&mut world, ConnId::new(1));
    assert!(
        taken(&mut world)
            .iter()
            .all(|effect| !matches!(effect, Effect::Watch(_))),
        "a dropped root needs no unfollow"
    );
}
