//! The adapter against a fake server on this machine, fetches and a build's download: bodies cut
//! at their cap, declared or not; a status that is not success said with its code; redirects
//! followed and held to the rule; a build's download checked against its pinned SHA-256, a wrong
//! one refused and its file gone.

#![allow(clippy::unwrap_used, clippy::panic, reason = "test code")]

#[path = "support/server.rs"]
mod server;

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::time::Duration;

use localixd_http::{Client, HttpError, Pinned};
use server::{Reply, ok, serve};
use sha2::{Digest as _, Sha256};

fn client() -> Client {
    Client::new(Duration::from_secs(10))
}

fn digest(bytes: &[u8]) -> Pinned {
    let hex = Sha256::digest(bytes)
        .iter()
        .fold(String::new(), |mut hex, byte| {
            let _ = write!(hex, "{byte:02x}");
            hex
        });
    Pinned::from_hex(&hex).unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn reads_a_body_and_cuts_it_off_at_its_cap_declared_or_not() {
    let declared = Reply {
        status: 200,
        headers: vec![("content-length".to_owned(), (1u64 << 30).to_string())],
        body: Vec::new(),
        delay: Duration::ZERO,
    };
    let base = serve([("/x", ok("x".repeat(100))), ("/big", declared)].into())
        .await
        .base;
    let url = format!("{base}/x");
    assert_eq!(client().get(&url, 100).await.unwrap().len(), 100);
    let cut = client().get(&url, 99).await.unwrap_err();
    assert!(cut.to_string().contains("is larger than"), "{cut}");
    let big = client()
        .get(&format!("{base}/big"), 1024)
        .await
        .unwrap_err();
    assert_eq!(big.to_string(), format!("{base}/big is larger than 1 KiB"));
}

#[tokio::test(flavor = "multi_thread")]
async fn says_a_status_that_is_not_success_and_fetches_only_what_may_be_fetched() {
    let server = serve(BTreeMap::new()).await;
    let base = server.base.clone();
    let missing = client()
        .get(&format!("{base}/none.svg"), 1024)
        .await
        .unwrap_err();
    assert_eq!(missing.to_string(), format!("{base}/none.svg answered 404"));
    for refused in ["http://example.com/r.json", "file:///r.json", "ftp://a/b"] {
        let error = client().get(refused, 1024).await.unwrap_err();
        assert_eq!(error, HttpError::NotFetchable(refused.to_owned()));
    }
    assert_eq!(server.asked(), 1, "a refused address is never asked");
}

#[tokio::test(flavor = "multi_thread")]
async fn follows_a_redirect_on_this_machine_and_refuses_one_to_another() {
    let to = |location: &str| Reply {
        status: 302,
        headers: vec![("location".to_owned(), location.to_owned())],
        body: Vec::new(),
        delay: Duration::ZERO,
    };
    let routes = [
        ("/old", to("/new")),
        ("/new", ok("moved")),
        ("/away", to("http://example.com/x")),
        ("/loop", to("/loop")),
    ];
    let base = serve(routes.into()).await.base;
    assert_eq!(
        client().get(&format!("{base}/old"), 64).await.unwrap(),
        b"moved"
    );
    let away = client().get(&format!("{base}/away"), 64).await.unwrap_err();
    assert_eq!(
        away,
        HttpError::NotFetchable("http://example.com/x".to_owned())
    );
    let looping = client().get(&format!("{base}/loop"), 64).await.unwrap_err();
    assert!(
        looping.to_string().contains("redirected more than"),
        "{looping}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_download_matching_its_pin_is_kept_one_that_does_not_leaves_nothing() {
    let build = b"#!/bin/sh\necho installed-agent\n".to_vec();
    let base = serve([("/agent.tar.gz", ok(build.clone()))].into())
        .await
        .base;
    let url = format!("{base}/agent.tar.gz");
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("download");
    let written = client()
        .download(&url, &digest(&build), 1 << 20, &file)
        .await
        .unwrap();
    assert_eq!(written, build.len() as u64);
    assert_eq!(std::fs::read(&file).unwrap(), build);
    std::fs::remove_file(&file).unwrap();

    let wrong = Pinned::from_hex(&"c".repeat(64)).unwrap();
    let refused = client()
        .download(&url, &wrong, 1 << 20, &file)
        .await
        .unwrap_err();
    assert!(refused.to_string().contains("its SHA-256 is"), "{refused}");
    assert!(refused.to_string().contains(&"c".repeat(64)));
    assert_eq!(
        std::fs::read_dir(folder.path()).unwrap().count(),
        0,
        "nothing is left"
    );

    let over = client()
        .download(&url, &digest(&build), 8, &file)
        .await
        .unwrap_err();
    assert!(over.to_string().contains("is larger than"), "{over}");
    let gone = client()
        .download(&format!("{base}/none"), &digest(&build), 64, &file)
        .await
        .unwrap_err();
    assert!(gone.to_string().contains("404"), "{gone}");
    assert_eq!(
        std::fs::read_dir(folder.path()).unwrap().count(),
        0,
        "nothing is left"
    );
}

#[test]
fn no_download_without_a_pinned_digest() {
    assert!(Pinned::from_hex("").is_none());
    assert!(Pinned::from_hex("abc").is_none());
    assert!(Pinned::from_hex(&"g".repeat(64)).is_none());
    let pinned = Pinned::from_hex(&"AB".repeat(32)).unwrap();
    assert_eq!(pinned.hex(), "ab".repeat(32));
}
