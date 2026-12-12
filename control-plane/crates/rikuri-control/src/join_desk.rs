//! The new node's join desk (household plan P4; the owner's answers 1a and 2A
//! of 2026-12-11). Typing `JOIN` on the node's screen asks the daemon, over a
//! Unix socket in the state folder, for a join code; the daemon keeps the code
//! only in memory, for as long as the screen holds that socket open, and
//! streams the 6-digit check and the outcome back to the screen. A host
//! reaches the desk over the node's HTTPS port with the ALPN protocol
//! [`JOIN_ALPN`]. One join runs at a time; every refusal is sent to the screen
//! in words, never swallowed.
//! Record: docs/build-records/2026-12-11-household-t3-join.md

use std::fmt;
use std::future::Future;
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::net::{UnixListener, UnixStream};
use tokio::sync::mpsc;
use tracing::{debug, error, info, warn};

use crate::hostname::{self, NodeName};
use crate::join::{CodeGate, SessionKey};
use crate::join_household::{self, MoveError, TransferError};
use crate::join_link::{self, LinkError};
use crate::join_wire::CHANNEL_LEN;
use crate::state::StateDir;
use crate::{node_id, node_key};

/// The screen's socket, in the state folder (both units share it).
pub const SOCKET: &str = "join.sock";
pub use crate::join_wire::JOIN_ALPN;
/// The longest request line the desk reads from the screen.
pub const MAX_REQUEST: usize = 16;

/// What the desk tells the screen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Screen {
    /// The join code to show, `1234-5678`.
    Code(String),
    /// A host's 6-digit check, to compare with the host's page.
    Check(String),
    /// A join ended without joining; why, in words.
    Refused(String),
    /// The host proved the code: the transfer follows.
    Proven,
    /// The node installed the household under this name.
    Joined(String),
    /// The node installed the household under this name (the first), but
    /// could not take that name as its hostname; why, in words.
    Unnamed(String, String),
}

impl Screen {
    /// One line of the socket protocol, without its newline.
    pub fn line(&self) -> String {
        match self {
            Screen::Code(code) => format!("code {code}"),
            Screen::Check(check) => format!("check {check}"),
            Screen::Refused(why) => format!("refused {why}"),
            Screen::Proven => "proven".to_owned(),
            Screen::Joined(name) => format!("joined {name}"),
            Screen::Unnamed(name, why) => format!("unnamed {name} {why}"),
        }
    }

    /// Reads one line of the socket protocol; `None` for anything else.
    pub fn parse(line: &str) -> Option<Screen> {
        let line = line.strip_suffix('\n').unwrap_or(line);
        if line == "proven" {
            return Some(Screen::Proven);
        }
        let (word, rest) = line.split_once(' ')?;
        match word {
            "code" => Some(Screen::Code(rest.to_owned())),
            "check" => Some(Screen::Check(rest.to_owned())),
            "refused" => Some(Screen::Refused(rest.to_owned())),
            "joined" => Some(Screen::Joined(rest.to_owned())),
            "unnamed" => {
                let (name, why) = rest.split_once(' ')?;
                Some(Screen::Unnamed(name.to_owned(), why.to_owned()))
            }
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DeskError {
    /// No code is shown on the node's screen.
    NotArmed,
    /// Another join is running.
    Busy,
    /// The node already has an owner: it joins no household.
    Claimed,
    /// The clock could not be read.
    Clock,
    /// The system's random source failed.
    Random,
    Link(LinkError),
    /// A desk with no state folder (a test desk) installs no household.
    NoState,
    /// The household was not received or installed: why, in words.
    Transfer(String),
}

impl fmt::Display for DeskError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DeskError::NotArmed => f.write_str("no join code is shown on this node's screen"),
            DeskError::Busy => f.write_str("another node is joining: try again when it ends"),
            DeskError::Claimed => {
                f.write_str("this node already has an owner, so it cannot join a household")
            }
            DeskError::Clock => f.write_str("this node's clock could not be read"),
            DeskError::Random => f.write_str("the system's random source failed"),
            DeskError::Link(e) => write!(f, "{e}"),
            DeskError::NoState => f.write_str("this desk has no state folder to install into"),
            DeskError::Transfer(why) => f.write_str(why),
        }
    }
}

impl std::error::Error for DeskError {}

struct Armed {
    gate: CodeGate,
    screen: mpsc::UnboundedSender<Screen>,
    busy: AtomicBool,
}

/// The daemon's desk: at most one armed code.
pub struct JoinDesk {
    slot: Mutex<Option<Arc<Armed>>>,
    now: fn() -> Option<u64>,
    /// The node's state folder, whose owner refuses every join; `None` only
    /// for a desk made by [`JoinDesk::new`], which tests of the protocol use.
    state: Option<StateDir>,
    /// The household name, once this node installed a household: the
    /// daemon then starts again under the household's CA.
    joined: tokio::sync::watch::Sender<Option<NodeName>>,
    /// Where the node asks systemd-hostnamed for its household name (the
    /// system bus); `None` only for a [`JoinDesk::new`] desk, which installs
    /// nothing.
    bus: Option<PathBuf>,
}

/// How [`until_joined`] ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ended {
    /// This node installed a household under this name: start again.
    Joined(NodeName),
    /// The daemon is stopping.
    Stopped,
}

/// Waits until this node installed a household, or `stop` completes. A stop
/// wins when both are ready.
pub async fn until_joined(desk: Arc<JoinDesk>, stop: impl Future<Output = ()>) -> Ended {
    tokio::select! {
        biased;
        () = stop => Ended::Stopped,
        name = desk.joined() => Ended::Joined(name),
    }
}

/// The screen's hold on an armed code: dropping it disarms the code, unless a
/// later `arm` already replaced it.
pub struct Ticket {
    desk: Arc<JoinDesk>,
    armed: Arc<Armed>,
    /// The code, then each check and outcome, for the screen.
    pub screen: mpsc::UnboundedReceiver<Screen>,
}

impl Drop for Ticket {
    fn drop(&mut self) {
        let mut slot = self.desk.slot.lock().unwrap_or_else(|e| e.into_inner());
        if slot.as_ref().is_some_and(|a| Arc::ptr_eq(a, &self.armed)) {
            *slot = None;
            info!("join code withdrawn: the screen let it go");
        }
    }
}

/// Holds the armed code's join as running; dropping it lets the next join in.
struct Running(Arc<Armed>);

impl Drop for Running {
    fn drop(&mut self) {
        self.0.busy.store(false, Ordering::SeqCst);
    }
}

impl JoinDesk {
    /// `now` reads the clock in seconds since 1970 (`None`: unreadable).
    pub fn new(now: fn() -> Option<u64>) -> Arc<JoinDesk> {
        Arc::new(JoinDesk {
            slot: Mutex::new(None),
            now,
            state: None,
            joined: tokio::sync::watch::channel(None).0,
            bus: None,
        })
    }

    /// The node's desk: as [`JoinDesk::new`], and on a node with an owner
    /// (`owner.json` in `dir`) it arms no code and serves no join. After an
    /// install it takes the household name as its hostname through `bus`.
    pub fn for_node(dir: StateDir, now: fn() -> Option<u64>, bus: PathBuf) -> Arc<JoinDesk> {
        Arc::new(JoinDesk {
            slot: Mutex::new(None),
            now,
            state: Some(dir),
            joined: tokio::sync::watch::channel(None).0,
            bus: Some(bus),
        })
    }

    /// Asks systemd-hostnamed to name the node `name`, as the rename route
    /// does; why not, in words.
    async fn take_name(&self, name: &NodeName) -> Result<(), String> {
        let Some(bus) = self.bus.as_ref() else {
            return Err("this desk has no system bus to ask".to_owned());
        };
        let uid = hostname::own_uid()
            .map_err(|e| format!("the service's own user could not be read: {e}"))?;
        hostname::set_static_hostname(bus, uid, name, hostname::BUS_TIMEOUT)
            .await
            .map_err(|e| e.to_string())
    }

    /// Completes with the household name once this node installed a
    /// household through this desk; never before.
    pub async fn joined(&self) -> NodeName {
        let mut rx = self.joined.subscribe();
        loop {
            if let Some(name) = rx.borrow_and_update().clone() {
                return name;
            }
            if rx.changed().await.is_err() {
                // The sender is this desk's own field: never while `self`
                // lives.
                std::future::pending::<()>().await;
            }
        }
    }

    /// Whether the node has an owner. `owner.json` is what makes a node
    /// claimed (`owner::exists`), as the claim screen reads it.
    fn claimed(&self) -> bool {
        self.state.as_ref().is_some_and(crate::owner::exists)
    }

    /// A new code for the screen; it replaces any code shown before. The
    /// ticket's first message is the code.
    pub fn arm(self: &Arc<Self>) -> Result<Ticket, DeskError> {
        if self.claimed() {
            return Err(DeskError::Claimed);
        }
        let now = (self.now)().ok_or(DeskError::Clock)?;
        let gate = CodeGate::new(now).map_err(|_| DeskError::Random)?;
        let (tx, rx) = mpsc::unbounded_channel();
        let _ = tx.send(Screen::Code(gate.code().display()));
        let armed = Arc::new(Armed {
            gate,
            screen: tx,
            busy: AtomicBool::new(false),
        });
        *self.slot.lock().unwrap_or_else(|e| e.into_inner()) = Some(armed.clone());
        info!("join code armed and shown on the node's screen (never logged)");
        Ok(Ticket {
            desk: self.clone(),
            armed,
            screen: rx,
        })
    }

    /// Whether a code is armed.
    pub fn armed(&self) -> bool {
        self.slot
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .is_some()
    }

    /// Runs the new node's side of one join on `stream`, whose TLS exporter
    /// value is `channel`, and then, on the node's desk, receives and
    /// installs the household on the same stream (part 5c). The screen sees
    /// the check and each outcome; every failure is sent to it in words. An
    /// install cut part way is forgotten at once ([`join_household::finish_join`]),
    /// so the node holds no half of a household.
    pub async fn serve_and_join<S>(
        &self,
        stream: &mut S,
        channel: [u8; CHANNEL_LEN],
    ) -> Result<NodeName, DeskError>
    where
        S: AsyncRead + AsyncWrite + Unpin,
    {
        let Some(dir) = self.state.as_ref() else {
            return Err(DeskError::NoState);
        };
        let (key, running) = self.link(stream, channel).await?;
        // `running` keeps the join busy until the transfer ends.
        let armed = &running.0;
        let refuse = |why: String| {
            let _ = armed.screen.send(Screen::Refused(why.clone()));
            warn!(why = %why, "join: the household was not received");
            Err(DeskError::Transfer(why))
        };
        let now = match (self.now)() {
            Some(now) => now,
            None => return refuse(DeskError::Clock.to_string()),
        };
        let me = match node_id::ensure(dir, now) {
            Ok(me) => me,
            Err(e) => return refuse(format!("this node's id could not be read or made: {e}")),
        };
        let my_key = match node_key::load(dir) {
            Ok(Some(key)) => key.public().to_vec(),
            Ok(None) => return refuse("this node's key is missing".to_owned()),
            Err(e) => return refuse(format!("this node's key could not be read: {e}")),
        };
        match join_household::joiner_transfer(stream, &key, dir, &me, &my_key).await {
            Ok(name) => {
                info!(name = %name.as_str(), "join: this node installed the household");
                // Its name in the household becomes its hostname, as a
                // rename during setup does; a failure is shown and logged,
                // and the node keeps its present name.
                match self.take_name(&name).await {
                    Ok(()) => {
                        let _ = armed.screen.send(Screen::Joined(name.as_str().to_owned()));
                    }
                    Err(why) => {
                        error!(name = %name.as_str(), why = %why, "join: the node could not take its household name");
                        let _ = armed
                            .screen
                            .send(Screen::Unnamed(name.as_str().to_owned(), why));
                    }
                }
                // The daemon starts again under the household's CA.
                self.joined.send_replace(Some(name.clone()));
                Ok(name)
            }
            Err(e) => {
                if matches!(e, MoveError::Transfer(TransferError::Install(_))) {
                    match join_household::finish_join(dir) {
                        Ok(_) => {}
                        Err(f) => {
                            return refuse(format!(
                                "{e}; forgetting the half-written household also failed ({f}): \
                                 the node finishes it at its next start"
                            ));
                        }
                    }
                }
                refuse(e.to_string())
            }
        }
    }

    /// Runs the new node's side of one join on `stream`, whose TLS exporter
    /// value is `channel`. The screen sees the check and the outcome.
    pub async fn serve<S>(
        &self,
        stream: &mut S,
        channel: [u8; CHANNEL_LEN],
    ) -> Result<SessionKey, DeskError>
    where
        S: AsyncRead + AsyncWrite + Unpin,
    {
        self.link(stream, channel).await.map(|(key, _)| key)
    }

    async fn link<S>(
        &self,
        stream: &mut S,
        channel: [u8; CHANNEL_LEN],
    ) -> Result<(SessionKey, Running), DeskError>
    where
        S: AsyncRead + AsyncWrite + Unpin,
    {
        let armed = self
            .slot
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
            .ok_or(DeskError::NotArmed)?;
        // A code armed before the owner claimed the node takes no join.
        if self.claimed() {
            let _ = armed
                .screen
                .send(Screen::Refused(DeskError::Claimed.to_string()));
            warn!("join refused: this node already has an owner");
            return Err(DeskError::Claimed);
        }
        if armed.busy.swap(true, Ordering::SeqCst) {
            let _ = armed.screen.send(Screen::Refused(
                "another node tried to join while a join was running: it was refused".to_owned(),
            ));
            return Err(DeskError::Busy);
        }
        let running = Running(armed.clone());
        let now = self.now;
        let screen = armed.screen.clone();
        // An unreadable clock reads as 0, before the code was made: the gate
        // refuses the code as expired (fail closed).
        let result = join_link::joiner(
            stream,
            channel,
            &armed.gate,
            move || now().unwrap_or(0),
            move |check| {
                let _ = screen.send(Screen::Check(check.to_string()));
            },
        )
        .await;
        match result {
            Ok(key) => {
                let _ = armed.screen.send(Screen::Proven);
                info!("join: the host proved the code");
                Ok((key, running))
            }
            Err(e) => {
                let _ = armed.screen.send(Screen::Refused(e.to_string()));
                warn!(error = %e, "join refused");
                Err(DeskError::Link(e))
            }
        }
    }
}

/// Binds the screen's socket in the state folder, replacing a leftover one.
pub fn bind_console(dir: &StateDir) -> io::Result<UnixListener> {
    let path = dir.path(SOCKET);
    match std::fs::remove_file(&path) {
        Ok(()) => debug!("removed a leftover join socket"),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    let listener = UnixListener::bind(&path)?;
    // Only the daemon's own user may ask for a code, whatever the umask (the
    // state folder is 0700 as well).
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
    Ok(listener)
}

/// Serves the screen's socket until `shutdown` completes. A connection that
/// sends `JOIN` gets a code and holds it while it stays open.
pub async fn serve_console(
    listener: UnixListener,
    desk: Arc<JoinDesk>,
    shutdown: impl Future<Output = ()>,
) {
    let mut shutdown = std::pin::pin!(shutdown);
    loop {
        tokio::select! {
            accepted = listener.accept() => match accepted {
                Ok((stream, _)) => {
                    tokio::spawn(console_connection(stream, desk.clone()));
                }
                Err(e) => {
                    warn!(error = %e, "join socket: accept failed");
                    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
                }
            },
            () = &mut shutdown => break,
        }
    }
}

async fn write_line(stream: &mut (impl AsyncWrite + Unpin), screen: &Screen) -> io::Result<()> {
    stream
        .write_all(format!("{}\n", screen.line()).as_bytes())
        .await?;
    stream.flush().await
}

async fn console_connection(stream: UnixStream, desk: Arc<JoinDesk>) {
    let (read, mut write) = stream.into_split();
    let mut read = BufReader::new(read.take(MAX_REQUEST as u64));
    let mut line = String::new();
    match read.read_line(&mut line).await {
        Ok(_) if line.trim().eq_ignore_ascii_case("JOIN") => {}
        Ok(_) => {
            let _ = write_line(&mut write, &Screen::Refused("unknown request".to_owned())).await;
            return;
        }
        Err(e) => {
            warn!(error = %e, "join socket: reading the request failed");
            return;
        }
    }
    let mut ticket = match desk.arm() {
        Ok(ticket) => ticket,
        Err(e) => {
            warn!(error = %e, "join code not armed");
            let _ = write_line(&mut write, &Screen::Refused(e.to_string())).await;
            return;
        }
    };
    let mut rest = read.into_inner();
    let mut byte = [0u8; 1];
    loop {
        tokio::select! {
            next = ticket.screen.recv() => {
                let Some(screen) = next else { return };
                if let Err(e) = write_line(&mut write, &screen).await {
                    debug!(error = %e, "join socket: the screen went away");
                    return;
                }
            }
            // The screen closing (or sending anything more) withdraws the code.
            _ = rest.read(&mut byte) => return,
        }
    }
}

/// The screen's side: connects to the daemon's socket in `dir` and asks for a
/// code. Read the answers with [`Screen::parse`], line by line.
pub async fn ask(dir: &Path) -> io::Result<BufReader<UnixStream>> {
    let mut stream = UnixStream::connect(dir.join(SOCKET)).await?;
    stream.write_all(b"JOIN\n").await?;
    stream.flush().await?;
    Ok(BufReader::new(stream))
}
