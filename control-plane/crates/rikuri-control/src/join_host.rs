//! The host's side of a node join (household plan P4, task 3 part 4): one
//! attempt at a time from this signed-in node to a new node's address, with
//! the code the owner typed. The attempt connects with the join's TLS client
//! (offering only the join's ALPN protocol), runs the exchange, and stops at
//! the 6-digit check until the owner confirms it, says it differs, or five
//! minutes pass; every refusal ends the attempt with words for the page.
//! Record: docs/build-records/2026-12-11-household-t3-join.md

use std::fmt;
use std::net::{IpAddr, SocketAddr};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use rustls_pki_types::ServerName;
use tokio::net::TcpStream;
use tokio::sync::{oneshot, watch};
use tokio::time::timeout;
use tokio_rustls::TlsConnector;
use tracing::{info, warn};

use crate::join::{Code, SessionKey};
use crate::join_link::{self, CONFIRM_TIMEOUT};
use crate::join_wire::{self, JOIN_ALPN};
use crate::state::StateDir;
use crate::trust::{self, Trust};

/// How long connecting and the TLS handshake may take.
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// The name the join's TLS client sends; the new node's certificate is not
/// checked by name (see `join_wire`), the exchange decides.
const JOIN_SERVER_NAME: &str = "rikurisetup.local";

/// Where an attempt stands, for the page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HostState {
    /// Connecting to the new node and exchanging keys.
    Connecting,
    /// The check to compare with the new node's screen; waiting for the
    /// owner's answer.
    Check(String),
    /// The owner confirmed; the code is being proven.
    Confirmed,
    /// The new node accepted the code; the household is being sent.
    Proven,
    /// The new node installed the household and this node lists it as
    /// joined, under this name.
    Added(String),
    /// The household may have reached the new node, but this node does not
    /// know that it installed it: this node lists it as still joining,
    /// under `name`; why, in words.
    Unsure { name: String, why: String },
    /// The attempt ended without joining; why, in words.
    Refused(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HostError {
    /// Another attempt is running.
    Busy,
    /// No check is waiting for an answer.
    NoCheck,
}

impl fmt::Display for HostError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            HostError::Busy => f.write_str("another node is being added: wait until it ends"),
            HostError::NoCheck => f.write_str("no check is waiting for an answer"),
        }
    }
}

impl std::error::Error for HostError {}

/// Why a typed address is not one a join may go to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TargetError {
    /// Not an IP address, with or without a port.
    NotAnAddress,
    /// An address outside the home network.
    NotHomeNetwork,
}

impl fmt::Display for TargetError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TargetError::NotAnAddress => f.write_str(
                "type the address the new node's screen shows, for example 192.168.1.23",
            ),
            TargetError::NotHomeNetwork => {
                f.write_str("a node can be added only from an address on your home network")
            }
        }
    }
}

impl std::error::Error for TargetError {}

/// The port a new node takes joins on: its HTTPS port.
pub const JOIN_PORT: u16 = 443;

/// The address the owner typed, as the new node's screen shows it
/// (`http://192.168.1.23`, `192.168.1.23`, `192.168.1.23:443`, `[fe80::1]`),
/// read as an IP address and a port (443 when none is typed). Only
/// addresses on the home network (private, link-local, loopback) are taken:
/// the join is LAN only. Names are not taken yet: finding a node by name
/// comes with the household's mDNS (task 4).
pub fn parse_target(text: &str) -> Result<SocketAddr, TargetError> {
    let text = text.trim();
    let text = text
        .strip_prefix("http://")
        .or_else(|| text.strip_prefix("https://"))
        .map_or(text, |rest| rest.strip_suffix('/').unwrap_or(rest));
    let addr = if let Ok(addr) = text.parse::<SocketAddr>() {
        addr
    } else {
        let bare = text
            .strip_prefix('[')
            .and_then(|rest| rest.strip_suffix(']'))
            .unwrap_or(text);
        let ip: IpAddr = bare.parse().map_err(|_| TargetError::NotAnAddress)?;
        SocketAddr::new(ip, JOIN_PORT)
    };
    if addr.port() == 0 || addr.ip().is_unspecified() {
        return Err(TargetError::NotAnAddress);
    }
    if trust::classify(addr.ip()) == Trust::Public {
        return Err(TargetError::NotHomeNetwork);
    }
    Ok(addr)
}

struct Attempt {
    state: watch::Sender<HostState>,
    answer: Mutex<Option<oneshot::Sender<bool>>>,
}

/// This node's join attempts: at most one at a time.
pub struct HostJoins {
    /// This node's state folder: its owner, household CA, node id and key,
    /// and the registry the new node is written into.
    dir: StateDir,
    /// Where this node's own name is read (its first name line).
    hostname_file: PathBuf,
    /// The clock, for the node id made at this node's first join.
    read_clock: fn() -> Option<u64>,
    slot: Mutex<Option<Arc<Attempt>>>,
    /// The latest attempt, followed for the page: running or ended.
    last: Mutex<Option<watch::Receiver<HostState>>>,
}

impl HostJoins {
    /// The join attempts of the node whose state folder is `dir` and whose
    /// name is read from `hostname_file`.
    pub fn for_node(
        dir: StateDir,
        hostname_file: PathBuf,
        read_clock: fn() -> Option<u64>,
    ) -> Arc<HostJoins> {
        Arc::new(HostJoins {
            dir,
            hostname_file,
            read_clock,
            slot: Mutex::new(None),
            last: Mutex::new(None),
        })
    }

    /// Where the latest attempt stands, or none since this node started.
    pub fn state(&self) -> Option<HostState> {
        self.last
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .map(|rx| rx.borrow().clone())
    }

    /// Starts an attempt to `target` (`host:port`) with `code`; the receiver
    /// follows it to its end.
    pub fn start(
        self: &Arc<Self>,
        target: String,
        code: Code,
    ) -> Result<watch::Receiver<HostState>, HostError> {
        let mut slot = self.slot.lock().unwrap_or_else(|e| e.into_inner());
        if slot.is_some() {
            return Err(HostError::Busy);
        }
        let (state, rx) = watch::channel(HostState::Connecting);
        let attempt = Arc::new(Attempt {
            state,
            answer: Mutex::new(None),
        });
        *slot = Some(attempt.clone());
        *self.last.lock().unwrap_or_else(|e| e.into_inner()) = Some(rx.clone());
        drop(slot);
        info!(%target, "join: adding a node");
        tokio::spawn(run(self.clone(), attempt, target, code));
        Ok(rx)
    }

    /// The owner's answer to the check on the page: `same` when the new
    /// node's screen shows the same digits.
    pub fn confirm(&self, same: bool) -> Result<(), HostError> {
        let attempt = self
            .slot
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
            .ok_or(HostError::NoCheck)?;
        // The answer's sender exists only while a check is shown: it is put
        // there when the check is, and taken by the first answer.
        let answer = attempt
            .answer
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
            .ok_or(HostError::NoCheck)?;
        // Shown before the answer is sent: once sent, the attempt may end at
        // once, and its end must not be overwritten.
        if same {
            attempt.state.send_replace(HostState::Confirmed);
        }
        answer.send(same).map_err(|_| HostError::NoCheck)
    }
}

async fn run(joins: Arc<HostJoins>, attempt: Arc<Attempt>, target: String, code: Code) {
    let end = match attempt_join(&attempt, &target, &code).await {
        Ok(_key) => {
            info!(%target, "join: the new node accepted the code");
            HostState::Proven
        }
        Err(why) => {
            warn!(%target, %why, "join: adding the node failed");
            HostState::Refused(why)
        }
    };
    // Free the slot before the end is seen, so the page can start again.
    *joins.slot.lock().unwrap_or_else(|e| e.into_inner()) = None;
    attempt.state.send_replace(end);
}

async fn attempt_join(attempt: &Attempt, target: &str, code: &Code) -> Result<SessionKey, String> {
    let tcp = match timeout(CONNECT_TIMEOUT, TcpStream::connect(target)).await {
        Ok(Ok(tcp)) => tcp,
        Ok(Err(e)) => return Err(format!("could not reach {target}: {e}")),
        Err(_) => return Err(format!("could not reach {target}: no answer in time")),
    };
    let name = ServerName::try_from(JOIN_SERVER_NAME).map_err(|e| e.to_string())?;
    let connector = TlsConnector::from(join_wire::host_client_config());
    let mut tls = match timeout(CONNECT_TIMEOUT, connector.connect(name, tcp)).await {
        Ok(Ok(tls)) => tls,
        Ok(Err(e)) => {
            return Err(format!(
                "the node at {target} refused the join's connection (it may not be a Rikuri node \
                 ready to join): {e}"
            ));
        }
        Err(_) => return Err(format!("the node at {target} did not answer in time")),
    };
    if tls.get_ref().1.alpn_protocol() != Some(JOIN_ALPN) {
        return Err(format!("the node at {target} does not take joins"));
    }
    let channel = join_wire::channel(tls.get_ref().1).map_err(|e| e.to_string())?;
    join_link::host(&mut tls, channel, code, |check| {
        let (tx, rx) = oneshot::channel();
        *attempt.answer.lock().unwrap_or_else(|e| e.into_inner()) = Some(tx);
        attempt
            .state
            .send_replace(HostState::Check(check.to_string()));
        // No answer within five minutes is no.
        async move { matches!(timeout(CONFIRM_TIMEOUT, rx).await, Ok(Ok(true))) }
    })
    .await
    .map_err(|e| e.to_string())
}
