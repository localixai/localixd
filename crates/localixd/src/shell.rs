//! The shell (AGENTS.md R4, P1, P2, E5): the one task that owns the core. It takes mail from a
//! bounded mailbox (async-bounded-channel: an adapter that outpaces the core waits, S6), arms one
//! timer, for the moment [`Core::next_due`] names and no other, and hands every effect to the
//! [`Executor`], which reaches the adapters. Nothing else touches the core, so nothing locks.
//! A connection a listener accepted is mail too: the executor registers it and the core hears
//! it opened before any of its frames, which come later through the same mailbox. A frame comes
//! as the wire carried it ([`Mail::Frame`]): the executor speaks the connection's ACP version
//! (`crate::versions`, D3) and makes the core's inputs of it here, in this one task, so a
//! connection's translator has one owner. What a translation makes for the core while frames go
//! out (an answer a v1 harness gives later, said now) is taken before the next mail.

use std::future::Future;

use localixd_contracts::frame::Inbound;
use localixd_contracts::time::Now;
use localixd_core::{ConnId, Core, Effect, HarnessConn, Input};
use tokio::sync::mpsc;
use tokio::time::Instant;

/// How deep the mailbox is before an adapter waits to send: the bound on what the core may fall
/// behind by. Its size is taken from the bench (D8) when the link's load is measured (wave 4).
pub const MAILBOX: usize = 1024;

/// What reaches the shell.
#[derive(Debug)]
pub enum Mail<C> {
    /// An event for the core.
    Input(Input),
    /// A client connection a listener accepted, for the executor to register.
    Open(C),
    /// A frame a connection delivered, as the wire carried it.
    Frame(Arrived),
}

/// A frame from a connection, before its ACP version is spoken.
#[derive(Debug)]
pub enum Arrived {
    /// From a client.
    Client(ConnId, Inbound),
    /// From a harness.
    Harness(HarnessConn, Inbound),
}

/// Carries out the core's effects: the shell's seam to the adapters (fakes in the simulation,
/// V2).
pub trait Executor {
    /// A connection a listener accepted, as the executor takes it.
    type Connection;

    /// Does one effect, in the order the core gave it. Its outcome, when it has one, comes back
    /// as later mail.
    fn execute(&mut self, effect: Effect) -> impl Future<Output = ()>;

    /// Registers an accepted connection and gives the input that says it opened.
    fn open(&mut self, connection: Self::Connection) -> Input;

    /// Takes a frame a connection delivered: the inputs it makes are kept for [`Self::made`], and
    /// what its version answers at once is sent back to the connection.
    fn arrived(&mut self, frame: Arrived) -> impl Future<Output = ()>;

    /// The next input made of frames (arrived, or answered by a translation while the core's
    /// frames went out), in order; none when nothing waits.
    fn made(&mut self) -> Option<Input>;

    /// Called once every effect of one input is carried out: what is said once for many of them
    /// (`access.log`'s revocations) is said now.
    fn settled(&mut self) {}

    /// Sees an input before the core takes it, to forget what it says is gone (a connection
    /// closed, a process ended); never changes it.
    fn heard(&mut self, input: &Input);
}

/// Runs the core until it says [`Effect::Exit`] or every sender of `mailbox` is gone, then gives
/// it back.
pub async fn run<X: Executor>(
    mut core: Core,
    mut mailbox: mpsc::Receiver<Mail<X::Connection>>,
    executor: &mut X,
) -> Core {
    let started = Instant::now();
    let mut effects = Vec::with_capacity(64);
    loop {
        let input = if let Some(input) = executor.made() {
            input
        } else {
            let due = core.next_due();
            tokio::select! {
                biased;
                mail = mailbox.recv() => match mail {
                    Some(Mail::Input(input)) => input,
                    Some(Mail::Open(connection)) => executor.open(connection),
                    Some(Mail::Frame(frame)) => {
                        executor.arrived(frame).await;
                        continue;
                    }
                    None => return core,
                },
                () = sleep_until(started, due) => Input::Due,
            }
        };
        executor.heard(&input);
        // The effects are taken out before any is carried out, so an executor that waits (a full
        // outbox) never holds the core's buffer; the shell's own is reused (mem-reuse-collections).
        effects.extend(core.on(now(started), input));
        let mut exit = false;
        for effect in effects.drain(..) {
            exit |= matches!(effect, Effect::Exit);
            executor.execute(effect).await;
        }
        executor.settled();
        if exit {
            return core;
        }
    }
}

/// The core's clock: milliseconds since the shell started.
fn now(started: Instant) -> Now {
    Now::from_millis(u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX))
}

/// Waits for the due moment, or forever when nothing is due: no timer is armed then.
async fn sleep_until(started: Instant, due: Option<Now>) {
    match due {
        Some(due) => {
            let at = started + std::time::Duration::from_millis(due.as_millis());
            tokio::time::sleep_until(at).await;
        }
        None => std::future::pending().await,
    }
}
