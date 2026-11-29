//! The store as the fake world answers it: ids numbered from the harness's, records of what it
//! was asked for, every write done.

use localixd_contracts::ids::SessionId;
use localixd_contracts::store::SessionRecord;
use localixd_core::{SessionKey, StoreAnswer, StoreCall};

/// The store's answer to `call`.
pub(crate) fn answer(call: StoreCall) -> StoreAnswer {
    match call {
        StoreCall::IdFor {
            harness_session, ..
        } => StoreAnswer::Id(id_of(&harness_session)),
        StoreCall::Get(_) => StoreAnswer::Record(None),
        StoreCall::Find { .. } => StoreAnswer::Found(None),
        StoreCall::Facts(_) => StoreAnswer::Facts(Box::default()),
        StoreCall::Rebind { .. }
        | StoreCall::Remove(_)
        | StoreCall::Rename { .. }
        | StoreCall::Keep(_)
        | StoreCall::SaveFacts { .. } => StoreAnswer::Done,
        StoreCall::Records(keys) => StoreAnswer::Records(keys.into_iter().map(record).collect()),
    }
}

/// The store's id for a harness session: `h-0001` is `s-1`, `o-0001` (made outside) is
/// `s-o-0001`.
fn id_of(harness_session: &str) -> SessionId {
    let number = harness_session.trim_start_matches("h-");
    let number = number
        .parse::<u64>()
        .map_or_else(|_| number.to_owned(), |n| n.to_string());
    SessionId::new(format!("s-{number}"))
}

/// The record the store keeps of a harness session.
fn record(key: SessionKey) -> SessionRecord {
    SessionRecord {
        id: id_of(&key.harness_session),
        harness: key.harness,
        harness_session: key.harness_session,
        cwd: key.cwd,
        title: None,
        kept: true,
    }
}
