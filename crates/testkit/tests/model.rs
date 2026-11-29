//! The core's routing against a model of it (AGENTS.md V1): any sequence of client steps, every
//! outcome delivered in order after each, gives each request the answer the model says, from the
//! protocol's rules alone: a method no family serves is `-32601` and params that do not parse
//! `-32602`, whatever came before; `initialize` is answered; anything else before it is `-32600`;
//! `session/new` after it is a session under the store's next id; a closed connection is
//! answered nothing.

use std::collections::{BTreeMap, BTreeSet};

use localixd_contracts::frame::ReqId;
use localixd_core::ConnId;
use localixd_testkit::{Op, Run};
use proptest::prelude::*;

/// What the model says a request gets.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Said {
    Initialized,
    Session(String),
    Code(i32),
}

fn op() -> impl Strategy<Value = Op> {
    prop_oneof![
        2 => Just(Op::Open),
        1 => (0..4_usize).prop_map(Op::Close),
        2 => (0..4_usize).prop_map(Op::Initialize),
        3 => (0..4_usize).prop_map(Op::New),
        1 => (0..4_usize).prop_map(Op::Unknown),
        1 => (0..4_usize).prop_map(Op::Malformed),
    ]
}

/// The model: which connections are open and initialized, and what each request gets.
#[derive(Default)]
struct Model {
    open: Vec<ConnId>,
    initialized: BTreeSet<ConnId>,
    conns: u64,
    next: BTreeMap<ConnId, u64>,
    sessions: u64,
    said: BTreeMap<(ConnId, ReqId), Said>,
}

impl Model {
    fn conn(&self, at: usize) -> Option<ConnId> {
        self.open.get(at % self.open.len().max(1)).copied()
    }

    fn ask(&mut self, at: usize, said: impl FnOnce(&mut Self, ConnId) -> Said) {
        let Some(conn) = self.conn(at) else { return };
        let next = self.next.entry(conn).or_insert(1);
        let req = ReqId::new(*next);
        *next += 1;
        let answer = said(self, conn);
        self.said.insert((conn, req), answer);
    }

    fn apply(&mut self, op: Op) {
        match op {
            Op::Open => {
                self.conns += 1;
                self.open.push(ConnId::new(self.conns));
            }
            Op::Close(at) => {
                if let Some(conn) = self.conn(at) {
                    self.open.retain(|open| *open != conn);
                }
            }
            Op::Initialize(at) => self.ask(at, |model, conn| {
                model.initialized.insert(conn);
                Said::Initialized
            }),
            Op::New(at) => self.ask(at, |model, conn| {
                if model.initialized.contains(&conn) {
                    model.sessions += 1;
                    Said::Session(format!("s-{}", model.sessions))
                } else {
                    Said::Code(-32600)
                }
            }),
            Op::Unknown(at) => self.ask(at, |_, _| Said::Code(-32601)),
            Op::Malformed(at) => self.ask(at, |_, _| Said::Code(-32602)),
            // The list's and the outside's steps are the session list's model's (`tests/index/`).
            Op::Deliver
            | Op::Crash
            | Op::Tick(_)
            | Op::List(_)
            | Op::Outside
            | Op::Resume(_)
            | Op::Prompt(_)
            | Op::Speak
            // The machine's steps answer by the fake machine, not by this model's conns.
            | Op::Idle
            | Op::Files(_)
            | Op::Git(_)
            | Op::Machine(_)
            | Op::Refresh(_)
            | Op::Install => {}
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 256, ..ProptestConfig::default() })]

    #[test]
    fn every_request_gets_what_the_model_says(ops in proptest::collection::vec(op(), 0..60)) {
        let (mut run, mut model) = (Run::new(1), Model::default());
        for op in ops {
            run.apply(op);
            run.settle_in_order();
            model.apply(op);
        }
        let mut got = BTreeMap::new();
        for (key, answers) in &run.log().answers {
            prop_assert_eq!(answers.len(), 1, "{:?} answered {} times", key, answers.len());
            let said = match &answers[0] {
                Ok(result) if result.get("protocolVersion").is_some() => Said::Initialized,
                Ok(result) => Said::Session(result["sessionId"].as_str().unwrap_or_default().to_owned()),
                Err(code) => Said::Code(*code),
            };
            got.insert(*key, said);
        }
        prop_assert_eq!(got, model.said);
        prop_assert!(run.log().to_closed.is_empty());
        prop_assert_eq!(run.core().sessions().len(), usize::try_from(model.sessions).unwrap());
    }
}
