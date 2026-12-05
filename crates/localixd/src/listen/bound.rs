//! `serve`'s listeners bound as the settings decided (`ListenPlan`: its flags over `daemon.toml`
//! over the defaults): the socket it claimed, then the TCP port when one is set, taken after the
//! socket so a second `serve` is refused first. The start's log says what is listened on and where
//! each value came from, and warns when a port other machines reach carries tokens in the clear.

use localixd_config::daemon::{ListenPlan, Port};
use localixd_core::{Level, Log};
use localixd_transport::{Socket, Tcp, TransportError};

use super::{ListenSetup, Listening, start};

/// Binds what `plan` says and starts listening.
///
/// # Errors
/// [`TransportError::Bind`] when the TCP port is taken or not this machine's.
pub async fn bind(
    socket: Socket,
    plan: &ListenPlan,
    setup: &ListenSetup,
) -> Result<Listening, TransportError> {
    let tcp = match &plan.port {
        Some(port) => {
            let address = port.tcp();
            let bound = Tcp::bind(&address.host.to_string(), address.port).await?;
            Some((bound, port.clone()))
        }
        None => None,
    };
    let log = setup.log;
    log.write(&Log::new(Level::Info, "socket.listening").with("path", socket.path().display()));
    if let Some((bound, port)) = &tcp {
        log.write(&said(plan, port, bound.port().unwrap_or(0)));
        if let Port::Network { tcp, .. } = port {
            let said = Log::new(Level::Warn, "tcp.insecure")
                .with("host", tcp.host)
                .with("reason", "tokens cross the network in plain ws://");
            log.write(&said);
        }
    }
    Ok(start(socket, tcp, setup))
}

/// `tcp.listening`: the address, the port taken, who may connect, and where each came from.
fn said(plan: &ListenPlan, port: &Port, taken: u16) -> Log {
    let allow = match port {
        Port::Loopback(_) => "this machine".to_owned(),
        Port::Network { allow, .. } => format!("this machine,{allow}"),
    };
    Log::new(Level::Info, "tcp.listening")
        .with("host", port.tcp().host)
        .with("port", taken)
        .with("from", plan.from.tcp.as_str())
        .with("allow", allow)
        .with("allow_from", plan.from.allow.as_str())
        .with("insecure", matches!(port, Port::Network { .. }))
        .with("insecure_from", plan.from.insecure.as_str())
        .with("origins", plan.origins.len())
        .with("origins_from", plan.from.origins.as_str())
}
