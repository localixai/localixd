//! The fuzz targets' seeds, run on stable with each target's property (V5): every seed in
//! `fuzz/corpus/ext_request` is a call that parses and reads back as itself, so the corpus a
//! fuzzing run starts from stays valid as the contract changes.

#![allow(clippy::unwrap_used, clippy::panic, reason = "test code")]

use localixd_contracts::ext::methods::Request;

#[test]
fn every_ext_request_seed_parses_and_reads_back_as_itself() {
    let dir =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fuzz/corpus/ext_request");
    let mut seeds = 0;
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        let text = std::fs::read_to_string(&path).unwrap();
        let (method, params) = text.split_once('\n').unwrap_or((&text, ""));
        let call = Request::parse(method, (!params.is_empty()).then_some(params))
            .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
        let again = Request::parse(method, Some(&call.params_text().unwrap())).unwrap();
        assert_eq!(again, call, "{}", path.display());
        seeds += 1;
    }
    assert!(seeds >= 5, "{seeds} seeds");
}

#[test]
fn a_call_of_no_method_of_ours_or_with_wrong_params_is_refused() {
    assert!(Request::parse("_ai.localix/nothing", None).is_err());
    assert!(
        Request::parse("_ai.localix/files/list", Some("{}")).is_err(),
        "no root"
    );
    assert!(
        Request::parse("_ai.localix/files/list", Some("[\"/code\"]")).is_err(),
        "an array"
    );
    let listed = Request::parse("_ai.localix/files/list", Some(r#"{"root":"/code"}"#)).unwrap();
    assert_eq!(
        listed.params_text().unwrap(),
        r#"{"root":"/code","path":""}"#,
        "the default path"
    );
}
