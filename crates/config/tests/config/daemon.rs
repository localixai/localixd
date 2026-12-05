//! `daemon.toml`: where the daemon listens, its link set and taken out, and its edits keeping the
//! person's text.

use localixd_config::daemon::{DaemonSettings, Host, Link};

const URL: &str = "wss://remote.example.com/daemon/link";

fn link() -> Link {
    Link {
        url: URL.try_into().unwrap(),
    }
}

fn parse(text: &str) -> DaemonSettings {
    DaemonSettings::parse(text).unwrap()
}

#[test]
fn defaults_to_the_socket_alone() {
    let settings = parse("");
    assert!(settings.listen.socket);
    assert_eq!(settings.listen.tcp, None);
    assert_eq!(settings.listen.allowed_origins, []);
    assert_eq!(settings.link, None);
}

#[test]
fn takes_a_port_an_allow_list_and_origins_and_refuses_a_name_to_resolve() {
    let settings = parse(
        "[listen]\ntcp = \"127.0.0.1:7787\"\nallowed_origins = [\"http://localhost:5173\"]\n",
    );
    let tcp = settings.listen.tcp.unwrap();
    assert_eq!(
        (tcp.host.to_string(), tcp.port),
        ("127.0.0.1".to_owned(), 7787)
    );
    assert_eq!(
        parse("[listen]\ntcp = \"[::1]:9\"\n")
            .listen
            .tcp
            .unwrap()
            .host,
        Host::Ip("::1".parse().unwrap())
    );
    // A network address reads; whether it is listened on is protected mode's (`listen.rs`).
    let away = parse(
        "[listen]\ntcp = \"0.0.0.0:7787\"\nallow = [\"192.168.1.0/24\", \"10.0.0.5\"]\ninsecure = true\n",
    );
    assert!(!away.listen.tcp.unwrap().is_loopback());
    assert_eq!(away.listen.allow.len(), 2);
    assert!(away.listen.insecure);
    assert_eq!(parse(&away.print().unwrap()), away);
    let named = DaemonSettings::parse("[listen]\ntcp = \"example.com:7787\"\n").unwrap_err();
    assert!(named.to_string().contains("host:port"), "{named}");
    assert!(DaemonSettings::parse("[listen]\nallow = [\"192.168.1.5/24\"]\n").is_err());
    assert!(DaemonSettings::parse("[listen]\ninsecure = \"yes\"\n").is_err());
    assert!(DaemonSettings::parse("[listen]\nallowed_origins = [\"*\"]\n").is_err());
    assert!(DaemonSettings::parse("[listen]\nport = 1\n").is_err());
}

#[test]
fn an_empty_file_gets_the_table_alone() {
    let edited = DaemonSettings::edit_link("", Some(&link())).unwrap();
    assert_eq!(edited.text, format!("[link]\nurl = \"{URL}\"\n"));
    assert_eq!(parse(&edited.text).link, Some(link()));
}

#[test]
fn the_rest_of_the_file_and_its_comments_are_kept_a_link_replaced_in_place() {
    let before = [
        "# where serve listens",
        "[listen]",
        "tcp = \"127.0.0.1:7787\" # for the browser",
        "",
        "[link] # the way out",
        "url = \"ws://127.0.0.1:9/daemon/link\"",
        "",
    ]
    .join("\n");
    let edited = DaemonSettings::edit_link(&before, Some(&link())).unwrap();
    assert!(!edited.rewritten);
    assert!(edited.text.contains("# where serve listens"));
    assert!(
        edited
            .text
            .contains("tcp = \"127.0.0.1:7787\" # for the browser")
    );
    assert!(edited.text.contains("[link] # the way out"));
    let read = parse(&edited.text);
    assert_eq!(read.link, Some(link()));
    assert_eq!(read.listen.tcp.unwrap().port, 7787);
}

#[test]
fn taking_the_link_out_leaves_the_rest() {
    let before = "[listen]\nsocket = true\n\n[link]\nurl = \"wss://a.example/l\"\n";
    let edited = DaemonSettings::edit_link(before, None).unwrap();
    assert!(!edited.text.contains("[link]"));
    let read = parse(&edited.text);
    assert!(read.listen.socket);
    assert_eq!(read.link, None);
    let alone = DaemonSettings::edit_link("[listen]\nsocket = true\n", None).unwrap();
    assert_eq!(alone.text, "[listen]\nsocket = true\n");
}

/// An inline table is edited where it is, not the file written afresh.
#[test]
fn an_inline_table_the_line_edit_could_not_place_says_the_same() {
    let edited =
        DaemonSettings::edit_link("link = { url = \"wss://a.example/l\" }\n", Some(&link()))
            .unwrap();
    assert_eq!(parse(&edited.text).link, Some(link()));
    assert!(!edited.rewritten, "{}", edited.text);
}

#[test]
fn a_link_that_still_names_a_device_is_a_broken_file_links_name_none() {
    let named = "[link]\nurl = \"wss://a.example/l\"\ndevice = \"remote\"\n";
    assert!(DaemonSettings::edit_link(named, Some(&link())).is_err());
}

#[test]
fn a_broken_file_throws() {
    assert!(DaemonSettings::edit_link("[listen]\nnope = 1\n", Some(&link())).is_err());
}

#[test]
fn a_link_is_wss_or_ws_to_this_machine() {
    for good in [
        URL,
        "ws://127.0.0.1:9/l",
        "ws://localhost/l",
        "ws://[::1]/l",
        "WSS://Remote.Example/l",
    ] {
        assert!(
            localixd_config::daemon::LinkUrl::try_from(good).is_ok(),
            "{good}"
        );
    }
    for bad in [
        "ws://remote.example/l",
        "https://a.example/l",
        "wss://",
        "ws://10.0.0.1/l",
    ] {
        assert!(
            localixd_config::daemon::LinkUrl::try_from(bad).is_err(),
            "{bad}"
        );
    }
}

#[test]
fn harnesses_idle_minutes_is_one_minute_to_a_week_and_unset_says_the_daemons_own() {
    assert_eq!(parse("").harnesses.idle_minutes, None);
    let set = parse("[harnesses]\nidle_minutes = 30\n");
    assert_eq!(set.harnesses.idle_minutes.unwrap().millis(), 30 * 60_000);
    assert!(DaemonSettings::parse("[harnesses]\nidle_minutes = 10080\n").is_ok());
    for bad in ["0", "10081", "-1", "1.5", "\"10\""] {
        let text = format!("[harnesses]\nidle_minutes = {bad}\n");
        assert!(DaemonSettings::parse(&text).is_err(), "{bad}");
    }
    assert!(DaemonSettings::parse("[harnesses]\nidle = 10\n").is_err());
}

#[test]
fn harnesses_are_written_only_when_set_and_kept_by_a_link_edit() {
    assert!(!parse("").print().unwrap().contains("[harnesses]"));
    let set = parse("[harnesses]\nidle_minutes = 30\n");
    let printed = set.print().unwrap();
    assert!(
        printed.contains("[harnesses]\nidle_minutes = 30"),
        "{printed}"
    );
    assert_eq!(parse(&printed), set);
    let edited =
        DaemonSettings::edit_link("[harnesses]\nidle_minutes = 30\n", Some(&link())).unwrap();
    assert_eq!(edited.config.harnesses, set.harnesses);
    assert_eq!(parse(&edited.text).link, Some(link()));
}

#[test]
fn learning_the_harnesses_is_on_unless_said_off_and_written_back_as_said() {
    assert_eq!(parse("").harnesses.learn, None);
    let off = parse("[harnesses]\nlearn = false\n");
    assert_eq!(off.harnesses.learn, Some(false));
    let printed = off.print().unwrap();
    assert!(printed.contains("learn = false"), "{printed}");
    assert_eq!(parse(&printed), off);
    assert!(DaemonSettings::parse("[harnesses]\nlearn = \"no\"\n").is_err());
}
