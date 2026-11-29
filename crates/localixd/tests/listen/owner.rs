//! The owner's `token` (`listen/traces/owner.jsonl`): made when missing (`lxo_` and 32 random
//! bytes in URL-safe base64, a newline, 0600), never rewritten when it reads with text, made anew
//! when empty (the write narrowing a wider file to 0600); and the token, whichever it is, lets
//! the program in over TCP as `local`. Recorded from the Bun daemon but for its lines 2 and 3,
//! where this daemon differs on purpose: a present file wider than
//! 0600 is narrowed when read, with one warning naming the old mode; the Bun daemon left it 0644
//! and said nothing.

use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;

use crate::support::{access_log, free_port, open, recorded, serve, stop, tcp};
use localixd_conformance::Home;

fn mode(path: &Path) -> u32 {
    std::fs::metadata(path).unwrap().permissions().mode() & 0o777
}

fn set_mode(path: &Path, mode: u32) {
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
}

/// What a made token looks like, without its random part.
fn shape(text: &str) -> String {
    let token = text.strip_suffix('\n').unwrap_or("no newline");
    let made = token.strip_prefix("lxo_").is_some_and(|rest| {
        rest.len() == 43
            && rest
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
    });
    if made {
        "lxo_<43>\n".to_owned()
    } else {
        format!("{text:?}")
    }
}

/// One `serve` of `home`: the token file it left (its shape and mode), and whether its token
/// opened ACP over TCP.
async fn serve_once(home: &Home, port: u16) -> (String, String, u32) {
    let path = home.path().join("token");
    let child = serve(home).await;
    let text = std::fs::read_to_string(&path).unwrap();
    let auth = format!("Bearer {}", text.trim());
    let stream = tcp(port).await;
    let url = format!("ws://127.0.0.1:{port}/acp");
    drop(open(stream, &url, &[("authorization", &auth)]).await);
    stop(child).await;
    let mode = mode(&path);
    (text, shape(&std::fs::read_to_string(&path).unwrap()), mode)
}

/// What one daemon did with the owner's token, in order.
async fn owner_run() -> Vec<String> {
    let home = Home::new();
    let port = free_port();
    let toml = format!("[listen]\ntcp = \"127.0.0.1:{port}\"\n");
    std::fs::write(home.path().join("daemon.toml"), toml).unwrap();
    let path = home.path().join("token");
    let mut seen = Vec::new();

    // Missing: made, then kept byte for byte by the next start.
    let (made, made_shape, made_mode) = serve_once(&home, port).await;
    seen.push(format!("missing: {made_shape} {made_mode:o}"));
    let (again, _, again_mode) = serve_once(&home, port).await;
    seen.push(format!("kept: {} {again_mode:o}", again == made));

    // Present and wider than 0600: used unchanged; narrowed by the Rust daemon alone.
    std::fs::write(&path, "  lxo_given-by-hand \n").unwrap();
    set_mode(&path, 0o644);
    let (given, _, given_mode) = serve_once(&home, port).await;
    seen.push(format!("given: {given:?} {given_mode:o}"));
    let said = std::fs::read_to_string(home.path().join("daemon.log")).unwrap_or_default();
    let narrowed: Vec<&str> = said
        .lines()
        .filter(|line| line.contains("\"token.narrowed\""))
        .collect();
    let old_mode = narrowed
        .iter()
        .all(|line| line.contains("\"mode\":\"0644\""));
    seen.push(format!("narrowed: {} {old_mode}", narrowed.len()));

    // Empty and wider: made anew, the write narrowing it.
    std::fs::write(&path, "\n").unwrap();
    set_mode(&path, 0o644);
    let (_, empty_shape, empty_mode) = serve_once(&home, port).await;
    seen.push(format!("empty: {empty_shape} {empty_mode:o}"));

    seen.extend(access_log(home.path(), 4).await);
    seen
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_owners_token_is_made_kept_narrowed_and_connects_over_tcp() {
    let rust = owner_run().await;
    recorded("owner", &rust);
    let connect = r#":"connect","device":"local","via":"tcp"}"#;
    assert_eq!(
        rust,
        [
            "missing: lxo_<43>\n 600",
            "kept: true 600",
            "given: \"  lxo_given-by-hand \\n\" 600",
            "narrowed: 1 true",
            "empty: lxo_<43>\n 600",
            connect,
            connect,
            connect,
            connect,
        ]
    );
}
