//! Where `serve` listens, decided: `serve`'s flags over `[listen]` over the defaults, each value's
//! source, protected mode's refusals in their words, and the allow list against a simple model of
//! an address block (V1).

use std::net::IpAddr;

use localixd_config::daemon::{
    Allowed, DaemonSettings, Listen, ListenFlags, Origin, Port, Source, Tcp,
};
use proptest::prelude::*;

use super::properties::seeded;

fn listen(text: &str) -> Listen {
    DaemonSettings::parse(text).unwrap().listen
}

fn allowed(list: &[&str]) -> Vec<Allowed> {
    list.iter()
        .map(|each| Allowed::try_from(*each).unwrap())
        .collect()
}

fn origin(text: &str) -> Origin {
    Origin::try_from(text.to_owned()).unwrap()
}

fn ip(text: &str) -> IpAddr {
    text.parse().unwrap()
}

#[test]
fn the_defaults_are_the_socket_alone() {
    let plan = Listen::default().decide(&ListenFlags::default()).unwrap();
    assert!(plan.socket);
    assert_eq!(plan.port, None);
    assert_eq!(plan.origins, []);
    for from in [
        plan.from.tcp,
        plan.from.allow,
        plan.from.origins,
        plan.from.insecure,
    ] {
        assert_eq!(from, Source::Default);
    }
}

#[test]
fn flags_go_over_the_file_and_origins_are_added_to_its_own() {
    let file = listen(
        "[listen]\ntcp = \"127.0.0.1:7787\"\nallow = [\"10.0.0.5\"]\nallowed_origins = \
         [\"http://localhost:5173\"]\n",
    );
    let flags = ListenFlags {
        tcp: Some(Tcp::try_from("0.0.0.0:9000").unwrap()),
        allow: Some(allowed(&["192.168.1.0/24"])),
        origins: vec![
            origin("http://localhost:5173"),
            origin("https://app.example"),
        ],
        insecure: true,
    };
    let plan = file.decide(&flags).unwrap();
    let Some(Port::Network { tcp, allow }) = &plan.port else {
        panic!("{plan:?}");
    };
    assert_eq!(tcp.to_string(), "0.0.0.0:9000");
    assert_eq!(allow.to_string(), "192.168.1.0/24");
    assert_eq!(
        plan.origins,
        [
            origin("http://localhost:5173"),
            origin("https://app.example")
        ]
    );
    assert_eq!(
        [
            plan.from.tcp,
            plan.from.allow,
            plan.from.origins,
            plan.from.insecure
        ],
        [
            Source::Flag,
            Source::Flag,
            Source::FlagAndFile,
            Source::Flag
        ]
    );
    // Without flags, the file's own.
    let plan = file.decide(&ListenFlags::default()).unwrap();
    assert_eq!(plan.port, Some(Port::Loopback(file.tcp.unwrap())));
    assert_eq!(
        [
            plan.from.tcp,
            plan.from.allow,
            plan.from.origins,
            plan.from.insecure
        ],
        [Source::File, Source::File, Source::File, Source::Default]
    );
}

#[test]
fn a_loopback_port_needs_nothing_more_and_lets_in_this_machine_alone() {
    for text in ["127.0.0.1:7787", "localhost:7787", "[::1]:7787"] {
        let flags = ListenFlags {
            tcp: Some(Tcp::try_from(text).unwrap()),
            ..ListenFlags::default()
        };
        let port = Listen::default().decide(&flags).unwrap().port.unwrap();
        assert!(matches!(port, Port::Loopback(_)), "{text}");
        assert!(port.admits(ip("127.0.0.1")) && port.admits(ip("::1")));
        assert!(!port.admits(ip("192.168.1.9")));
    }
}

#[test]
fn a_network_port_is_refused_without_an_allow_list_and_insecure_saying_what_to_add() {
    let both = listen("[listen]\ntcp = \"0.0.0.0:7787\"\n")
        .decide(&ListenFlags::default())
        .unwrap_err()
        .to_string();
    assert!(
        both.starts_with("0.0.0.0:7787 ([listen] tcp in daemon.toml)"),
        "{both}"
    );
    assert!(
        both.contains("--allow <ip|cidr,...>") && both.contains("--insecure"),
        "{both}"
    );
    assert!(
        both.contains("in the clear") && both.contains("password login"),
        "{both}"
    );
    let flags = ListenFlags {
        tcp: Some(Tcp::try_from("[::]:7787").unwrap()),
        allow: Some(allowed(&["10.0.0.0/8"])),
        ..ListenFlags::default()
    };
    let insecure = Listen::default().decide(&flags).unwrap_err().to_string();
    assert!(insecure.starts_with("[::]:7787 (--listen)"), "{insecure}");
    assert!(insecure.contains("add --insecure"), "{insecure}");
    let allow = listen("[listen]\ntcp = \"192.168.1.5:7787\"\ninsecure = true\n")
        .decide(&ListenFlags::default())
        .unwrap_err()
        .to_string();
    assert!(
        allow.contains("add --allow") && !allow.contains("add --insecure"),
        "{allow}"
    );
    // An empty --allow takes the file's list away.
    let emptied = ListenFlags {
        allow: Some(Vec::new()),
        ..ListenFlags::default()
    };
    let file = listen("[listen]\ntcp = \"0.0.0.0:1\"\nallow = [\"10.0.0.5\"]\ninsecure = true\n");
    assert!(file.decide(&ListenFlags::default()).is_ok());
    assert!(file.decide(&emptied).is_err());
}

#[test]
fn a_network_port_lets_in_this_machine_and_the_list() {
    let flags = ListenFlags {
        tcp: Some(Tcp::try_from("0.0.0.0:7787").unwrap()),
        allow: Some(allowed(&["192.168.1.0/24", "fd00::/8"])),
        insecure: true,
        ..ListenFlags::default()
    };
    let port = Listen::default().decide(&flags).unwrap().port.unwrap();
    for (peer, admitted) in [
        ("127.0.0.1", true),
        ("::ffff:127.0.0.1", true),
        ("192.168.1.77", true),
        ("::ffff:192.168.1.77", true),
        ("fd00::1", true),
        ("192.168.2.1", false),
        ("8.8.8.8", false),
    ] {
        assert_eq!(port.admits(ip(peer)), admitted, "{peer}");
    }
}

/// The model: an address's bits, most significant first.
fn model_bits(address: IpAddr) -> Vec<bool> {
    let octets = match address {
        IpAddr::V4(ip) => ip.octets().to_vec(),
        IpAddr::V6(ip) => ip.octets().to_vec(),
    };
    octets
        .iter()
        .flat_map(|octet| (0..8).rev().map(move |at| octet >> at & 1 == 1))
        .collect()
}

/// The model's block: its first `prefix` bits kept, the rest zero, as an address.
fn model_masked(address: IpAddr, prefix: usize) -> IpAddr {
    let kept: Vec<bool> = model_bits(address)
        .iter()
        .enumerate()
        .map(|(at, bit)| at < prefix && *bit)
        .collect();
    let octets: Vec<u8> = kept
        .chunks(8)
        .map(|byte| byte.iter().fold(0, |sum, bit| sum << 1 | u8::from(*bit)))
        .collect();
    match address {
        IpAddr::V4(_) => IpAddr::from(<[u8; 4]>::try_from(octets).unwrap()),
        IpAddr::V6(_) => IpAddr::from(<[u8; 16]>::try_from(octets).unwrap()),
    }
}

/// An address of either family, often near a few blocks so the containing case is common.
fn address() -> impl Strategy<Value = IpAddr> {
    prop_oneof![
        any::<[u8; 4]>().prop_map(IpAddr::from),
        any::<[u8; 16]>().prop_map(IpAddr::from),
        (0_u8..4, any::<u8>()).prop_map(|(c, d)| IpAddr::from([10, 0, c, d])),
        (0_u16..4, any::<u16>()).prop_map(|(c, d)| IpAddr::from([0xfd00, 0, 0, 0, 0, 0, c, d])),
    ]
}

fn width(address: IpAddr) -> usize {
    if address.is_ipv4() { 32 } else { 128 }
}

proptest! {
    #![proptest_config(seeded(512))]

    /// A block contains exactly the addresses of its family that share its first bits.
    #[test]
    fn a_block_contains_what_the_model_says(base in address(), prefix in 0_usize..=128, peer in address()) {
        let prefix = prefix % (width(base) + 1);
        let net = model_masked(base, prefix);
        let entry = Allowed::try_from(format!("{net}/{prefix}")).unwrap();
        let canonical = peer.to_canonical();
        let model = canonical.is_ipv4() == net.is_ipv4()
            && model_bits(canonical).iter().take(prefix).eq(model_bits(net).iter().take(prefix));
        prop_assert_eq!(entry.contains(peer), model);
        prop_assert!(entry.contains(net));
        prop_assert_eq!(Allowed::try_from(entry.to_string()).unwrap(), entry);
    }

    /// A block with a bit set past its prefix is refused, never widened or narrowed.
    #[test]
    fn bits_past_the_prefix_are_refused(base in address(), prefix in 0_usize..=128) {
        let prefix = prefix % (width(base) + 1);
        let accepted = Allowed::try_from(format!("{base}/{prefix}")).is_ok();
        prop_assert_eq!(accepted, model_masked(base, prefix) == base);
    }

    /// Each value is the flag's when given, else the file's; the origins are both; a port is
    /// listened on exactly when it is loopback or has an allow list and insecure.
    #[test]
    fn the_merge_takes_flags_over_the_file(
        file_tcp in prop::option::of(0_usize..4),
        flag_tcp in prop::option::of(0_usize..4),
        file_allow in prop::collection::vec(0_usize..3, 0..3),
        flag_allow in prop::option::of(prop::collection::vec(0_usize..3, 0..3)),
        insecure in (any::<bool>(), any::<bool>()),
        origins in (prop::collection::vec(0_usize..3, 0..3), prop::collection::vec(0_usize..3, 0..3)),
    ) {
        const HOSTS: [&str; 4] = ["127.0.0.1:1", "[::1]:2", "0.0.0.0:3", "192.168.1.5:4"];
        const ALLOW: [&str; 3] = ["10.0.0.5", "192.168.1.0/24", "fd00::/8"];
        const PAGES: [&str; 3] = ["http://localhost:5173", "https://a.example", "http://b:1"];
        let tcp = |at: usize| Tcp::try_from(HOSTS[at]).unwrap();
        let list = |ats: &[usize]| ats.iter().map(|at| Allowed::try_from(ALLOW[*at]).unwrap()).collect::<Vec<_>>();
        let pages = |ats: &[usize]| ats.iter().map(|at| origin(PAGES[*at])).collect::<Vec<_>>();
        let file = Listen {
            tcp: file_tcp.map(tcp),
            allow: list(&file_allow),
            insecure: insecure.0,
            allowed_origins: pages(&origins.0),
            ..Listen::default()
        };
        let flags = ListenFlags {
            tcp: flag_tcp.map(tcp),
            allow: flag_allow.as_deref().map(list),
            origins: pages(&origins.1),
            insecure: insecure.1,
        };
        let want_tcp = flags.tcp.or(file.tcp);
        let want_allow = flags.allow.clone().unwrap_or_else(|| file.allow.clone());
        let want_insecure = insecure.0 || insecure.1;
        let listened = want_tcp.is_none_or(|tcp| {
            tcp.is_loopback() || (!want_allow.is_empty() && want_insecure)
        });
        match file.decide(&flags) {
            Ok(plan) => {
                prop_assert!(listened);
                prop_assert_eq!(plan.port.as_ref().map(|port| *port.tcp()), want_tcp);
                for page in file.allowed_origins.iter().chain(&flags.origins) {
                    prop_assert!(plan.origins.contains(page));
                }
                let known = |page: &Origin| {
                    file.allowed_origins.contains(page) || flags.origins.contains(page)
                };
                prop_assert!(plan.origins.iter().all(known));
                let tcp_from = match (flags.tcp, file.tcp) {
                    (Some(_), _) => Source::Flag,
                    (None, Some(_)) => Source::File,
                    (None, None) => Source::Default,
                };
                prop_assert_eq!(plan.from.tcp, tcp_from);
                if let Some(Port::Network { allow, .. }) = &plan.port {
                    prop_assert_eq!(allow.entries(), want_allow.as_slice());
                }
            }
            Err(refused) => {
                prop_assert!(!listened);
                prop_assert_eq!(Some(refused.tcp), want_tcp);
            }
        }
    }
}
