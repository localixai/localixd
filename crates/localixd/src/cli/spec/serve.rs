//! The `serve` command: its flags, each over its key in `daemon.toml`'s `[listen]`, and their
//! values read into the settings' own types before the daemon starts (P3). A value that does not
//! read is said as commander says an invalid option argument, exit 1.

use localixd_config::daemon::{Allowed, ListenFlags, Origin, Tcp};
use localixd_harness::text::TextError;

use super::super::given::Given;
use super::super::{Command, ServeFlags};
use super::{Opt, Spec, flag, leaf, valued};

const LISTEN: Opt = valued(
    "--listen <host:port>",
    "--listen",
    "the TCP port, over [listen] tcp: an IP address (0.0.0.0 or [::] for every interface) or \
     localhost; one other machines reach needs --allow and --insecure",
);
const ALLOW: Opt = valued(
    "--allow <list>",
    "--allow",
    "who else may connect to the TCP port, over [listen] allow: IP addresses and blocks such as \
     192.168.1.0/24, comma separated (this machine always may)",
);
const ORIGIN: Opt = valued(
    "--origin <list>",
    "--origin",
    "pages that may connect, added to [listen] allowed_origins, comma separated",
);
const INSECURE: Opt = flag(
    "--insecure",
    "let a port other machines reach carry tokens in plain ws://, over [listen] insecure (until \
     the encrypted password login comes)",
);

pub(super) const SERVE: Spec = leaf(
    "serve",
    "run the daemon in the foreground (localixd acp starts one in the background when none \
     runs): every client, on its socket or the TCP port --listen or daemon.toml sets, shares the \
     same sessions and agents; one already running is joined, not started twice; SIGTERM, Ctrl-C \
     or localixd stop stops it",
    &[],
    &[LISTEN, ALLOW, ORIGIN, INSECURE],
    |given: Given| {
        Command::Serve(ServeFlags {
            listen: given.value(LISTEN.long),
            allow: given.list(ALLOW.long),
            origin: given.list(ORIGIN.long),
            insecure: given.flag(INSECURE.long),
        })
    },
);

/// commander's words for an option argument its parser refused.
fn invalid(option: &Opt, given: &str, error: &TextError) -> String {
    format!(
        "error: option '{}' argument '{given}' is invalid. {error}",
        option.flags
    )
}

/// Each item of a comma separated list read with `read`.
fn each<T>(
    option: &Opt,
    items: Option<&[String]>,
    read: fn(String) -> Result<T, TextError>,
) -> Result<Option<Vec<T>>, String> {
    let Some(items) = items else {
        return Ok(None);
    };
    let given = items.join(",");
    let read: Result<Vec<T>, TextError> = items.iter().cloned().map(read).collect();
    read.map(Some)
        .map_err(|error| invalid(option, &given, &error))
}

/// `serve`'s flags in the settings' types.
///
/// # Errors
/// commander's words for the first value that does not read.
pub(crate) fn read(flags: ServeFlags) -> Result<ListenFlags, String> {
    let tcp = flags
        .listen
        .map(|text| Tcp::try_from(text.clone()).map_err(|error| invalid(&LISTEN, &text, &error)))
        .transpose()?;
    Ok(ListenFlags {
        tcp,
        allow: each(&ALLOW, flags.allow.as_deref(), Allowed::try_from)?,
        origins: each(&ORIGIN, flags.origin.as_deref(), Origin::try_from)?.unwrap_or_default(),
        insecure: flags.insecure,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flags(listen: Option<&str>, allow: Option<&[&str]>, origin: Option<&[&str]>) -> ServeFlags {
        let list = |items: &[&str]| items.iter().map(|item| (*item).to_owned()).collect();
        ServeFlags {
            listen: listen.map(str::to_owned),
            allow: allow.map(list),
            origin: origin.map(list),
            insecure: true,
        }
    }

    #[test]
    fn the_flags_read_into_the_settings_types() {
        let read = read(flags(
            Some("0.0.0.0:7787"),
            Some(&["10.0.0.5", "192.168.1.0/24"]),
            Some(&["https://app.example"]),
        ))
        .unwrap();
        assert_eq!(read.tcp.unwrap().to_string(), "0.0.0.0:7787");
        assert_eq!(read.allow.unwrap().len(), 2);
        assert_eq!(read.origins.len(), 1);
        assert!(read.insecure);
        assert_eq!(read_none(), ListenFlags::default());
    }

    fn read_none() -> ListenFlags {
        read(ServeFlags::default()).unwrap()
    }

    #[test]
    fn a_value_that_does_not_read_is_said_as_commander_says_it() {
        let listen = read(flags(Some("example.com:80"), None, None)).unwrap_err();
        assert!(
            listen.starts_with(
                "error: option '--listen <host:port>' argument 'example.com:80' is invalid. \
                 not host:port"
            ),
            "{listen}"
        );
        let allow = read(flags(None, Some(&["10.0.0.5", "lan"]), None)).unwrap_err();
        assert!(
            allow.starts_with(
                "error: option '--allow <list>' argument '10.0.0.5,lan' is invalid. \
                 not an IP address"
            ),
            "{allow}"
        );
        let origin = read(flags(None, None, Some(&["*"]))).unwrap_err();
        assert!(
            origin.contains("'--origin <list>' argument '*'"),
            "{origin}"
        );
    }

    #[test]
    fn the_command_line_gives_the_flags_to_serve() {
        let given = Given {
            args: Vec::new(),
            values: vec![
                ("--listen", Some("127.0.0.1:1".to_owned())),
                ("--allow", Some(" 10.0.0.5 , ,fd00::/8".to_owned())),
                ("--insecure", None),
            ],
        };
        let Some(run) = SERVE.run else {
            panic!("serve runs");
        };
        let Command::Serve(flags) = run(given) else {
            panic!("not serve");
        };
        assert_eq!(flags.listen.as_deref(), Some("127.0.0.1:1"));
        assert_eq!(
            flags.allow,
            Some(vec!["10.0.0.5".to_owned(), "fd00::/8".to_owned()])
        );
        assert_eq!(flags.origin, None);
        assert!(flags.insecure);
    }
}
