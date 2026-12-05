//! A harness signed in by ACP's own means through the daemon: a terminal method listed with what
//! a client runs for it, and an `auth/login` during which the harness asks its client a link and
//! a form tied to that request. The fake agent needs a sign-in here (`FAKE_AGENT_AUTH`, set by its
//! definition, so a terminal sign-in carries it too).

use localixd_conformance::{Daemon, Failure, Home, Outcome, ensure};
use serde_json::{Value, json};

const TERMINAL: &str = "sign_in_terminal_method_listed";
const LINK: &str = "sign_in_link_and_form_answered";

/// The fake's definition sets `FAKE_AGENT_AUTH`.
pub(crate) fn prepare(case: &str, home: &Home) -> Result<(), Failure> {
    if case != TERMINAL && case != LINK {
        return Ok(());
    }
    let config = home.path().join("harnesses.toml");
    let failed = |error: std::io::Error| Failure(format!("harnesses.toml: {error}"));
    let harnesses = std::fs::read_to_string(&config).map_err(failed)?;
    let set = "env = { FAKE_AGENT_AUTH = \"1\" }\n";
    std::fs::write(&config, format!("{harnesses}{set}")).map_err(failed)
}

/// The fake's program is a path of this machine's build; the daemon's requests to the client
/// are numbered at random.
pub(crate) fn shape(case: &str) -> Option<(&'static [&'static str], &'static [&'static str])> {
    match case {
        TERMINAL => Some((PROGRAM, &[])),
        LINK => Some((
            &[
                "/params/harnesses/0/authMethods/2/terminal/command",
                "/params/session/updatedAt",
                "/params/cursor",
            ],
            &[
                "/params/cwd",
                "/params/sessionId",
                "/params/session/cwd",
                "/result/sessionId",
                "/id",
            ],
        )),
        _ => None,
    }
}

/// Where the fake's program is told.
const PROGRAM: &[&str] = &[
    "/params/harnesses/0/authMethods/2/terminal/command",
    "/result/harnesses/0/authMethods/2/terminal/command",
];

fn initialize(daemon: &mut Daemon) -> Result<(), Failure> {
    let info = json!({ "name": "localixd-conformance", "version": "0" });
    let capabilities = json!({
        "_meta": localixd_contracts::meta::advertisement(),
        "elicitation": { "form": {}, "url": {} },
    });
    let init = json!({ "protocolVersion": 2, "capabilities": capabilities, "info": info });
    daemon.request("initialize", &init)?;
    Ok(())
}

/// The harness started by a sign-in call lists its methods; its terminal one says what to run:
/// the fake's program, the method's args, the variable its definition sets and the method's own.
pub(crate) fn sign_in_terminal_method_listed(daemon: &mut Daemon) -> Outcome {
    initialize(daemon)?;
    let meta = json!({ "ai.localix/harness": { "id": "fake" } });
    let out = daemon.request("auth/logout", &json!({ "_meta": meta }))?;
    ensure(out["result"] == json!({}), || format!("logout: {out}"))?;
    let listed = daemon.request("_ai.localix/harnesses/list", &json!({}))?;
    let terminal = &listed["result"]["harnesses"][0]["authMethods"][2];
    ensure(
        terminal["kind"] == "terminal"
            && terminal["terminal"]["args"] == json!(["--login"])
            && terminal["terminal"]["env"]
                == json!([
                    { "name": "FAKE_AGENT_AUTH", "value": "1" },
                    { "name": "FAKE_LOGIN", "value": "1" },
                ])
            && terminal["terminal"]["command"]
                .as_str()
                .is_some_and(|command| command.ends_with("fake-agent")),
        || format!("listed: {listed}"),
    )
}

/// The harness asks its client a link, says it completed, then a form, each tied to the
/// client's own `auth/login` by its id; the answers reach it, and a session can then be made.
pub(crate) fn sign_in_link_and_form_answered(daemon: &mut Daemon) -> Outcome {
    initialize(daemon)?;
    let login = json!({ "methodId": "link", "_meta": { "ai.localix/harness": { "id": "fake" } } });
    let id = daemon.call("auth/login", &login)?;
    let link = daemon.asked("elicitation/create")?;
    tied_to(&link, id, "url")?;
    daemon.answer(
        &link["id"],
        "elicitation/create",
        &json!({ "action": "accept" }),
    )?;
    let complete = daemon.notified("elicitation/complete")?;
    ensure(complete["elicitationId"] == "sign-in", || {
        format!("completed: {complete}")
    })?;
    let form = daemon.asked("elicitation/create")?;
    tied_to(&form, id, "form")?;
    let code = json!({ "action": "accept", "content": { "code": "123456" } });
    daemon.answer(&form["id"], "elicitation/create", &code)?;
    let signed = daemon.answered(id, "auth/login")?;
    ensure(signed["result"] == json!({}), || format!("login: {signed}"))?;
    let cwd = daemon.home().work().display().to_string();
    let made = daemon.request("session/new", &json!({ "cwd": cwd, "mcpServers": [] }))?;
    ensure(made["result"]["sessionId"].is_string(), || {
        format!("no session after the sign-in: {made}")
    })
}

/// `asked` is a question of `mode` tied to the client's request `id`.
fn tied_to(asked: &Value, id: u64, mode: &str) -> Outcome {
    let params = &asked["params"];
    ensure(
        params["requestId"] == json!(id)
            && params["mode"] == mode
            && params.get("sessionId").is_none(),
        || format!("asked: {asked}"),
    )
}
