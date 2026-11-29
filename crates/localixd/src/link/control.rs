//! The link's own socket: dialled with the credential as a bearer token and the machine's report in
//! `localix-machine`, read anew at each dial, then watched: every text frame, ping and pong is told
//! to the keeper, whose link machine keeps the silence deadline, and the end however it comes. The
//! keeper gives a dial up, or drops the link, by aborting this task: the socket goes with it, with
//! no close handshake to wait on.

use std::sync::Arc;

use localixd_link::report::{LINK_MACHINE_HEADER, ReportFacts};
use localixd_link::{Control, DialFailure, DialId};
use localixd_transport::{ControlEvent, DialError, DialTo, dial_control};
use tokio::sync::mpsc;
use tokio::task::AbortHandle;

use super::KeeperMail;

/// The most a frame on the link may hold: it carries `{"open": "<id>"}` and nothing else.
const CONTROL_BYTES: usize = 64 * 1024;

/// One dial of the link.
pub(super) struct Dialing {
    /// The link it belongs to.
    pub generation: u64,
    /// The dial.
    pub dial: DialId,
    /// Where.
    pub url: String,
    /// The credential.
    pub token: Arc<str>,
    /// The home of the account the daemon runs as, for the report.
    pub person: Arc<str>,
    /// Where what happens is told.
    pub keeper: mpsc::Sender<KeeperMail>,
}

/// Starts the dial on a task of its own; the handle aborts it.
pub(super) fn spawn(dialing: Dialing) -> AbortHandle {
    tokio::spawn(run(dialing)).abort_handle()
}

async fn run(dialing: Dialing) {
    let Dialing {
        generation,
        dial,
        url,
        token,
        person,
        keeper,
    } = dialing;
    let say = |event| {
        let keeper = keeper.clone();
        async move {
            keeper
                .send(KeeperMail::Control {
                    generation,
                    dial,
                    event,
                })
                .await
                .is_ok()
        }
    };
    let report = match report(&person).await {
        Ok(report) => report,
        Err(said) => {
            say(Control::Failed(DialFailure::Said(said))).await;
            return;
        }
    };
    let headers = [(LINK_MACHINE_HEADER, report)];
    let to = DialTo {
        url: &url,
        bearer: &token,
        headers: &headers,
        most: CONTROL_BYTES,
    };
    let mut socket = match dial_control(to).await {
        Ok(socket) => socket,
        Err(DialError::Refused { status }) => {
            say(Control::Failed(DialFailure::Status(status))).await;
            return;
        }
        Err(DialError::Failed(said)) => {
            let said = format!("no daemon on {url}: {said}");
            say(Control::Failed(DialFailure::Said(said))).await;
            return;
        }
    };
    if !say(Control::Opened).await {
        return;
    }
    loop {
        let (event, last) = match socket.next().await {
            ControlEvent::Text(text) => (Control::Text(text), false),
            ControlEvent::Heard => (Control::Heard, false),
            ControlEvent::Ended(reason) => (Control::Ended(reason), true),
        };
        if !say(event).await || last {
            return;
        }
    }
}

/// The machine's report as the header carries it: its name, host name, the daemon's version
/// and the person's home, read now (a renamed machine is reported at the next dial).
async fn report(person: &str) -> Result<String, String> {
    let facts = crate::machine::facts()
        .await
        .ok_or_else(|| "the machine's name could not be read".to_owned())?;
    let version = env!("CARGO_PKG_VERSION");
    ReportFacts::new(facts.name.as_str(), &facts.hostname, version, person)
        .and_then(|facts| facts.header())
        .map_err(|error| error.to_string())
}
