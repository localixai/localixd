//! What every link case stands on: the fake relay, the daemon's folder, its `serve`, and the
//! steps most cases share (link by a code, pair the browser that made it).

use crate::browser::{Browser, Session};
use localixd_conformance::serve::{self, Ran, Serve};
use localixd_conformance::{Failure, Home, Outcome, Relay, Trace, ensure};
use localixd_e2e::PairingCode;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// The link credential the relay gives a pairing.
pub(crate) const TOKEN: &str = "link-token-for-the-conformance-0123";

/// How long a link may take to come up.
pub(crate) const LINK_WITHIN: Duration = Duration::from_secs(20);

pub(crate) struct Rig {
    binary: PathBuf,
    pub(crate) relay: Relay,
    // Dropped before the folder it runs in.
    serve: Option<Serve>,
    pub(crate) home: Home,
    /// The opened ACP of the streams a case keeps, for the recorded trace.
    pub(crate) trace: Trace,
}

impl Rig {
    pub(crate) fn new(binary: &Path) -> Result<Self, Failure> {
        Ok(Self {
            binary: binary.into(),
            relay: Relay::start(TOKEN)?,
            serve: None,
            home: Home::new(),
            trace: Trace::default(),
        })
    }

    /// Starts `serve` in the rig's folder.
    pub(crate) fn serve(&mut self) -> Outcome {
        self.serve = Some(self.serve_in(&self.home)?);
        Ok(())
    }

    /// Starts another `serve` in `home`, kept by the case.
    pub(crate) fn serve_in(&self, home: &Home) -> Result<Serve, Failure> {
        Serve::start(&self.binary, home)
    }

    /// Runs `localixd <args>` in the rig's folder.
    pub(crate) fn command(&self, args: &[&str]) -> Result<Ran, Failure> {
        serve::run(&self.binary, &self.home, args)
    }

    /// A failure that quotes what `serve` logged.
    pub(crate) fn failed(&self, why: &str) -> Failure {
        self.serve
            .as_ref()
            .map_or_else(|| Failure(why.into()), |serve| serve.failed(why))
    }

    /// `[link]` and the credential written by hand, `serve` started, its link up.
    pub(crate) fn linked(&mut self) -> Outcome {
        serve::write_link(&self.home, &self.relay.link_url(), TOKEN)?;
        self.serve()?;
        self.relay.wait_link(1, LINK_WITHIN)
    }

    /// `localixd link <code> --service <relay>` with `serve` running: it must say the link is up.
    pub(crate) fn link(&self, code: &PairingCode) -> Outcome {
        let code = code.to_string();
        let service = self.relay.service();
        let ran = self.command(&["link", &code, "--service", &service])?;
        ensure(ran.code == Some(0), || format!("link: {ran:?}"))
    }

    /// `serve` started, linked by a new code, and the browser that made the code paired over
    /// the relay: its session, served as the device it became.
    pub(crate) fn paired(&mut self) -> Result<(Browser, Session), Failure> {
        let code = PairingCode::generate().map_err(|error| Failure(error.to_string()))?;
        self.serve()?;
        self.link(&code)?;
        self.relay.wait_link(1, LINK_WITHIN)?;
        let mut browser = Browser::new()?;
        let session = browser.pair(self.relay.stream()?, &code)?.served()?;
        Ok((browser, session))
    }

    /// Keeps a session's opened messages in the case's trace.
    pub(crate) fn keep(&mut self, session: &Session) {
        for (direction, message) in &session.messages {
            self.trace.push(*direction, message.clone());
        }
    }
}

/// A browser's device as the daemon names one: `web-` and 8 lower-case hex.
pub(crate) fn is_web_device(device: Option<&str>) -> bool {
    device
        .and_then(|id| id.strip_prefix("web-"))
        .is_some_and(|hex| {
            hex.len() == 8
                && hex
                    .bytes()
                    .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
        })
}
