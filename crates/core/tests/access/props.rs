//! The gate, the guard and the boundary against simple models of them (V1), on a fixed seed so a
//! failure repeats: the decision of every method's row for any grant, no path that leaves a
//! granted folder or enters the daemon's own let through, `_meta` cut to trace keys and nothing
//! else touched, and an address read the same however it is spelled.

use std::net::Ipv4Addr;

use localixd_contracts::access::{AskTarget, Capability, Decision, DeviceGrant, within};
use localixd_contracts::protocol::{AGENT_ACCESS_V2, EXTENSION_ACCESS, MethodAccess, Target};
use localixd_core::access::boundary::crossed;
use localixd_core::access::{Need, Reach, decision_for, needs_of, reaches_this_machine};
use proptest::prelude::*;

use crate::models::{
    FOLDERS, config, grant, json, keeps_what_may_cross, metas_hold_trace_keys_alone, model,
    rewritten, segments, target, verdict, without_meta,
};

proptest! {
    #![proptest_config(config(2048))]

    /// Every method of both tables, for any grant and target: what the gate decides is what the
    /// model says of the row's capability (V1, S1).
    #[test]
    fn the_gate_decides_every_row_as_the_model_does(
        grant in grant(),
        place in target(),
        allowed in any::<bool>(),
        at in 0..(AGENT_ACCESS_V2.len() + EXTENSION_ACCESS.len()),
    ) {
        let (method, access) = AGENT_ACCESS_V2.iter().chain(EXTENSION_ACCESS).nth(at).copied().unwrap();
        let MethodAccess::Needs(capability, target) = access else {
            return Ok(());
        };
        let reach = Reach::default();
        match target {
            Target::Root => {
                let error = needs_of(capability, target, &reach, Some(&place), None).unwrap_err();
                prop_assert_eq!(i32::from(error.code), -32602, "{}", method);
            }
            Target::Nothing => {
                let needs = needs_of(capability, target, &reach, Some(&place), None).unwrap();
                let expected = model(&grant, capability, &AskTarget::default(), allowed);
                prop_assert_eq!(verdict(&grant, &needs, allowed), expected, "{}", method);
            }
            Target::Session | Target::Open | Target::Option => {
                let needs = needs_of(capability, target, &reach, Some(&place), None).unwrap();
                prop_assert_eq!(verdict(&grant, &needs, allowed), model(&grant, capability, &place, allowed), "{}", method);
            }
            Target::Harness => {
                let at = AskTarget { folder: None, harness: place.harness.clone() };
                let reach = Reach::default().with_harness(place.harness);
                let needs = needs_of(capability, target, &reach, None, None).unwrap();
                prop_assert_eq!(verdict(&grant, &needs, allowed), model(&grant, capability, &at, allowed), "{}", method);
            }
            Target::New => {
                let reach = Reach::default();
                let needs = needs_of(capability, target, &reach, None, None).unwrap();
                prop_assert_eq!(verdict(&grant, &needs, allowed), model(&grant, capability, &AskTarget::default(), allowed), "{}", method);
            }
        }
    }

    /// One decision, any grant, target and capability: the gate's is the model's.
    #[test]
    fn one_decision_is_the_models(
        grant in grant(),
        place in target(),
        allowed in any::<bool>(),
        at in 0..16_usize,
    ) {
        let capability = Capability::ALL[at];
        let need = Need { capability, target: place.clone() };
        prop_assert_eq!(decision_for(&grant, &need, allowed), model(&grant, capability, &place, allowed));
    }

    /// No path a request names is inside a granted folder unless, read apart from the gate, it
    /// is; and none that reaches into the daemon's own folder gets past (S2).
    #[test]
    fn no_generated_path_escapes_a_granted_folder(path in segments(), root in proptest::sample::select(FOLDERS.to_vec())) {
        let walked = rewritten(&path);
        let inside = walked.starts_with(&format!("{root}/"));
        prop_assert_eq!(within(&path, root), inside, "{} walks to {}", path, walked);
        let grant = DeviceGrant { folders: Some(vec![root.to_owned()]), ..DeviceGrant::owner() };
        let at = AskTarget { folder: Some(path), harness: None };
        let need = Need { capability: Capability::SessionsStart, target: at };
        prop_assert_eq!(decision_for(&grant, &need, false) == Decision::Allow, inside);
    }

    /// `_meta` crossing: idempotent, every `_meta` left holds trace keys alone, nothing outside
    /// `_meta` changes, and every trace key crosses (D4).
    #[test]
    fn meta_crossing_cuts_exactly_what_may_not_cross(value in json()) {
        let once = crossed(value.clone());
        prop_assert_eq!(&crossed(once.clone()), &once);
        prop_assert!(metas_hold_trace_keys_alone(&once));
        prop_assert_eq!(without_meta(&once), without_meta(&value));
        prop_assert!(keeps_what_may_cross(&value, &once));
    }

    /// An IPv4 address is read by its bits however it is written, and whether it reaches here is
    /// what the system's own classes say (S1).
    #[test]
    fn an_ipv4_address_reaches_here_as_its_class_says(bits in any::<u32>(), form in 0..3_u8) {
        let address = Ipv4Addr::from(bits);
        let [a, b, ..] = address.octets();
        let expected = address.is_loopback()
            || address.is_private()
            || address.is_link_local()
            || a == 0
            || (a == 100 && (64..=127).contains(&b));
        let host = match form {
            0 => address.to_string(),
            1 => bits.to_string(),
            _ => format!("0x{bits:x}"),
        };
        prop_assert_eq!(reaches_this_machine(&format!("http://{host}/mcp")), expected, "{}", host);
    }

    /// A URL's case never changes whether it reaches here.
    #[test]
    fn case_does_not_matter(url in "[a-zA-Z:/\\[\\]0-9.%@x-]{0,40}") {
        prop_assert_eq!(reaches_this_machine(&url), reaches_this_machine(&url.to_ascii_lowercase()));
    }
}

/// The daemon's own folder is refused for a new session's folder and for a root, by any path
/// that walks into it, and a folder beside it is not.
#[test]
fn no_session_or_root_is_in_the_daemons_own_folder() {
    let home = Some("/home/me/.localixd");
    for cwd in [
        "/home/me/.localixd",
        "/home/me/.localixd/workspace",
        "/home/me/x/../.localixd/",
    ] {
        let made = needs_of(
            Capability::SessionsStart,
            Target::New,
            &with_cwd(cwd),
            None,
            home,
        );
        let error = made.unwrap_err();
        assert_eq!(
            error.message, "Invalid params: a folder of the daemon's own",
            "{cwd}"
        );
        assert!(
            needs_of(
                Capability::FilesRead,
                Target::Root,
                &with_root(cwd),
                None,
                home
            )
            .is_err()
        );
    }
    let beside = needs_of(
        Capability::SessionsStart,
        Target::New,
        &with_cwd("/home/me/.localixd-work"),
        None,
        home,
    );
    assert!(beside.is_ok());
}

fn with_cwd(cwd: &str) -> Reach {
    Reach::default().with_cwd(cwd)
}

fn with_root(root: &str) -> Reach {
    Reach::default().with_root(root)
}
