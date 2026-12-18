//! The claim screen at the node's console (`rikuri-control-plane claim-screen`,
//! on `tty1`, what the node's monitor shows by itself: owner directive 11,
//! 2026-12-11): the node's address, the CA fingerprint,
//! and a claim code that only a key press at the node arms (stage 1 change
//! 5c.1; owner, 2026-11-06). The code is shown here and nowhere else: only its
//! hash is kept. Record: docs/build-records/2026-11-06-5c1-control-plane-on-node.md

use std::fmt::Write as _;
use std::io::{BufReader, Write as _};
use std::net::{IpAddr, Ipv4Addr, UdpSocket};
use std::os::unix::net::UnixStream;

use crate::claim::{self, Code};
use crate::identity;
use crate::join_desk;
use crate::key_lost;
use crate::owner;
use crate::pass;
use crate::random;
use crate::state::StateDir;
use crate::tls;

/// What the lower half of the screen shows.
#[derive(Debug)]
pub enum Shown {
    /// Unclaimed, no code shown yet: Enter arms one.
    Prompt,
    /// A code just armed by Enter; the one place it is ever in clear.
    Code(Code),
    /// The node has an owner: Enter shows a sign-in pass (#186 H7).
    Claimed,
    /// A sign-in pass just armed by Enter on a claimed node; the one place it
    /// is ever in clear.
    Pass(Code),
    /// Arming failed; why, in full.
    Problem(String),
    /// The node's CA is lost (#186 H8): typing `NEW` makes a new one.
    IdentityLost,
    /// A new CA, just made by `NEW`: its fingerprint, to compare once the
    /// owner has installed it again.
    IdentityMade(String),
    /// The node key is lost or damaged (household task 3, task 2's flagged
    /// concern 2): what is wrong, as the daemon marked it. Nothing typed
    /// here arms or makes anything.
    NodeKeyLost(String),
    /// The node just left its household by `LEAVE` (owner's answer 1a,
    /// 2026-12-11): it starts over as a new unclaimed node.
    Left,
    /// `LEAVE` was typed but the node could not forget its folder; why, in
    /// full. The node still serves no pages and `LEAVE` can be typed again.
    LeaveFailed(String),
    /// Joining a household (household task 3; owner's answer 1a): the code
    /// the daemon armed, and what the join desk reported since.
    Join(JoinView),
    /// `JOIN` was typed but the join desk could not be asked, or it went
    /// away; why, in full.
    JoinProblem(String),
    /// `DRILL` was typed and systemd accepted the start of the update drill
    /// (owner directive 4): its menu takes this console, and this screen
    /// comes back when it ends.
    DrillStarted,
    /// `DRILL` was typed but the update drill could not be started; why, in
    /// full.
    DrillProblem(String),
}

/// The screen while joining.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JoinView {
    /// `1234-5678`.
    pub code: String,
    /// A host's 6-digit check, once one arrived.
    pub check: Option<String>,
    /// How the last join ended, if it did.
    pub outcome: Option<JoinOutcome>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JoinOutcome {
    Refused(String),
    Proven,
    /// The node installed the household under this name.
    Joined(String),
    /// The node installed the household under this name, but could not take
    /// it as its hostname; why.
    Unnamed(String, String),
}

/// Whether a typed line asks to join a household: `JOIN` (any case, spaces
/// around it aside) on a node with no owner and its identity whole. On a
/// claimed node it stays what any line is there: Enter.
pub fn wants_join(dir: &StateDir, typed: &str) -> bool {
    typed.trim().eq_ignore_ascii_case("join")
        && !identity_lost(dir)
        && node_key_lost(dir).is_none()
        && !owner::exists(dir)
}

/// Whether a typed line asks for the update drill (owner directive 4,
/// 2026-12-11): `DRILL` (any case, spaces around it aside) while the node's
/// identity and node key are whole. It only starts the drill's root unit;
/// every word of the drill itself is read by that unit from this keyboard.
pub fn wants_drill(dir: &StateDir, typed: &str) -> bool {
    typed.trim().eq_ignore_ascii_case("drill")
        && !identity_lost(dir)
        && node_key_lost(dir).is_none()
}

/// What the screen shows after `DRILL`: the drill's unit was started, or why
/// it was not.
pub fn on_drill(started: Result<(), String>) -> Shown {
    match started {
        Ok(()) => Shown::DrillStarted,
        Err(e) => Shown::DrillProblem(e),
    }
}

/// What the screen shows after one line from the join desk. A check or an
/// outcome arriving with no code on the screen is shown as a problem, never
/// as a join.
pub fn on_desk(shown: Shown, line: join_desk::Screen) -> Shown {
    use join_desk::Screen;
    match (shown, line) {
        (_, Screen::Code(code)) => Shown::Join(JoinView {
            code,
            check: None,
            outcome: None,
        }),
        (Shown::Join(mut view), Screen::Check(check)) => {
            view.check = Some(check);
            view.outcome = None;
            Shown::Join(view)
        }
        (Shown::Join(mut view), Screen::Refused(why)) => {
            view.outcome = Some(JoinOutcome::Refused(why));
            Shown::Join(view)
        }
        (Shown::Join(mut view), Screen::Proven) => {
            view.outcome = Some(JoinOutcome::Proven);
            Shown::Join(view)
        }
        (Shown::Join(mut view), Screen::Joined(name)) => {
            view.outcome = Some(JoinOutcome::Joined(name));
            Shown::Join(view)
        }
        (Shown::Join(mut view), Screen::Unnamed(name, why)) => {
            view.outcome = Some(JoinOutcome::Unnamed(name, why));
            Shown::Join(view)
        }
        (_, Screen::Refused(why)) => Shown::JoinProblem(why),
        (_, other) => Shown::JoinProblem(format!(
            "the control plane sent \"{}\" with no join code on this screen",
            other.line()
        )),
    }
}

/// The screen's side of the join desk, blocking (the claim screen has no
/// async runtime): asks for a code; dropping it withdraws the code, even
/// while the reader (a clone of the same socket) lives on another thread.
pub struct JoinLink {
    stream: UnixStream,
}

impl Drop for JoinLink {
    fn drop(&mut self) {
        // Shutting the socket down ends it for every clone; the daemon reads
        // the end and withdraws the code. An error means it is already gone.
        let _ = self.stream.shutdown(std::net::Shutdown::Both);
    }
}

impl JoinLink {
    /// Connects to the daemon's socket in `dir` and asks for a code; the
    /// reader yields the desk's lines.
    pub fn open(dir: &StateDir) -> std::io::Result<(JoinLink, BufReader<UnixStream>)> {
        let mut stream = UnixStream::connect(dir.path(join_desk::SOCKET))?;
        stream.write_all(b"JOIN\n")?;
        let reader = BufReader::new(stream.try_clone()?);
        Ok((JoinLink { stream }, reader))
    }
}

/// What the claim screen waits for: a key line, or a line from the join desk
/// tagged with the link it came from.
#[derive(Debug, PartialEq, Eq)]
pub enum Input {
    Line(String),
    /// The keys ended: the screen's unit starts it again.
    End,
    ReadError(String),
    Desk(u64, String),
    DeskGone(u64, String),
}

/// What the claim screen does after one input.
#[derive(Debug, PartialEq, Eq)]
pub enum Next {
    Draw,
    /// The keys ended.
    End,
    /// Reading the keys failed; why, in full.
    Failed(String),
}

/// The claim screen's state between inputs (household task 3): what it
/// shows, the open join link, and which link a desk line may come from. The
/// binary only draws [`ClaimLoop::shown`] and feeds it [`Input`]s; every
/// decision is here, where tests reach it.
pub struct ClaimLoop {
    dir: StateDir,
    shown: Shown,
    link: Option<JoinLink>,
    generation: u64,
    tx: std::sync::mpsc::Sender<Input>,
    clock: fn() -> Option<u64>,
    drill: fn() -> Result<(), String>,
}

impl ClaimLoop {
    /// `tx` is where a join link's reader sends the desk's lines; `drill`
    /// starts the update drill's unit (the binary's asks systemd over the
    /// bus).
    pub fn new(
        dir: StateDir,
        tx: std::sync::mpsc::Sender<Input>,
        clock: fn() -> Option<u64>,
        drill: fn() -> Result<(), String>,
    ) -> Self {
        let shown = initial(&dir);
        ClaimLoop {
            dir,
            shown,
            link: None,
            generation: 0,
            tx,
            clock,
            drill,
        }
    }

    pub fn dir(&self) -> &StateDir {
        &self.dir
    }

    pub fn shown(&self) -> &Shown {
        &self.shown
    }

    /// Whether a join link is open (the daemon holds a code for it).
    pub fn linked(&self) -> bool {
        self.link.is_some()
    }

    /// One input. Never shows a line from a link already let go.
    pub fn step(&mut self, input: Input) -> Next {
        match input {
            Input::Line(_) if matches!(self.shown, Shown::Left) => {
                // After LEAVE, until the daemon has started over: nothing
                // typed arms or joins anything.
                self.shown = after_left(&self.dir);
            }
            Input::Line(line) => self.on_line(&line),
            Input::Desk(id, line) if id == self.generation && self.link.is_some() => {
                let shown = std::mem::replace(&mut self.shown, Shown::Prompt);
                self.shown = match join_desk::Screen::parse(&line) {
                    Some(screen) => on_desk(shown, screen),
                    None => Shown::JoinProblem(format!(
                        "the control plane sent a line this screen does not know: {line:?}"
                    )),
                };
            }
            Input::DeskGone(id, why) if id == self.generation && self.link.is_some() => {
                self.link = None;
                // After an install the daemon starts again and closes the
                // join: the screen keeps saying the node joined.
                if !matches!(
                    &self.shown,
                    Shown::Join(JoinView {
                        outcome: Some(JoinOutcome::Joined(_) | JoinOutcome::Unnamed(..)),
                        ..
                    })
                ) {
                    self.shown = Shown::JoinProblem(format!(
                        "the control plane closed the join ({why}); the code no longer works"
                    ));
                }
            }
            // From a link already let go.
            Input::Desk(..) | Input::DeskGone(..) => {}
            Input::End => return Next::End,
            Input::ReadError(e) => return Next::Failed(e),
        }
        Next::Draw
    }

    fn on_line(&mut self, line: &str) {
        let joining =
            self.link.is_some() || matches!(self.shown, Shown::Join(_) | Shown::JoinProblem(_));
        if !joining && wants_drill(&self.dir, line) {
            self.shown = on_drill((self.drill)());
            return;
        }
        if !joining && !wants_join(&self.dir, line) {
            self.shown = match (self.clock)() {
                Some(now) => self::line(&self.dir, line, now),
                None => {
                    Shown::Problem("the node's clock cannot be read: no code would work".to_owned())
                }
            };
            return;
        }
        // Enter while joining stops it: the link is let go, so the daemon
        // withdraws the code. JOIN asks again.
        self.link = None;
        self.generation += 1;
        if !wants_join(&self.dir, line) {
            self.shown = initial(&self.dir);
            return;
        }
        self.shown = match JoinLink::open(&self.dir) {
            Ok((opened, reader)) => {
                self.link = Some(opened);
                let desk = self.tx.clone();
                let id = self.generation;
                std::thread::spawn(move || read_desk(reader, id, &desk));
                // The code arrives in a moment, or a refusal.
                initial(&self.dir)
            }
            Err(e) => Shown::JoinProblem(format!(
                "the control plane's join desk could not be reached: {e}"
            )),
        };
    }
}

/// Sends each key line, then [`Input::End`] or [`Input::ReadError`], and
/// returns; it returns as well once nobody listens.
pub fn read_keys<R: std::io::BufRead>(mut keys: R, tx: &std::sync::mpsc::Sender<Input>) {
    loop {
        let mut line = String::new();
        let input = match keys.read_line(&mut line) {
            Ok(0) => Input::End,
            Ok(_) => Input::Line(line),
            Err(e) => Input::ReadError(e.to_string()),
        };
        let last = !matches!(input, Input::Line(_));
        if tx.send(input).is_err() || last {
            return;
        }
    }
}

/// Sends each line of link `id`, then one [`Input::DeskGone`] saying how it
/// ended, and returns; it returns as well once nobody listens.
pub fn read_desk<R: std::io::BufRead>(mut desk: R, id: u64, tx: &std::sync::mpsc::Sender<Input>) {
    loop {
        let mut line = String::new();
        let input = match desk.read_line(&mut line) {
            Ok(0) => Input::DeskGone(id, "it ended the connection".to_owned()),
            Ok(_) => Input::Desk(id, line),
            Err(e) => Input::DeskGone(id, e.to_string()),
        };
        let last = matches!(input, Input::DeskGone(..));
        if tx.send(input).is_err() || last {
            return;
        }
    }
}

/// The CA certificate's SHA-256 fingerprint, as a browser shows it.
#[derive(Debug)]
pub enum Fingerprint {
    Made(String),
    /// No CA yet: the daemon makes it at its first start.
    NotYet,
    Unreadable(String),
}

/// What the screen shows before any key is pressed. It never arms a code: a
/// code exists in clear only after a key press at the node.
pub fn initial(dir: &StateDir) -> Shown {
    if identity_lost(dir) {
        return Shown::IdentityLost;
    }
    if let Some(wrong) = node_key_lost(dir) {
        return Shown::NodeKeyLost(wrong);
    }
    if owner::exists(dir) {
        Shown::Claimed
    } else {
        Shown::Prompt
    }
}

/// Enter at the node: on an unclaimed node, a new claim code replaces any old
/// one; on a claimed node, a new sign-in pass does (#186 H7).
pub fn press_enter(dir: &StateDir, now_unix: u64) -> Shown {
    if owner::exists(dir) {
        return match pass::arm(dir, now_unix) {
            Ok(pass) => Shown::Pass(pass),
            Err(e) => Shown::Problem(e.to_string()),
        };
    }
    match claim::arm(dir, now_unix) {
        Ok(code) => Shown::Code(code),
        Err(e) => Shown::Problem(e.to_string()),
    }
}

/// A line typed at the screen. While the identity is lost (#186 H8), only
/// `NEW` (any case, spaces around it aside) does anything: it makes the new
/// CA. Otherwise the line is Enter, whatever it says.
pub fn line(dir: &StateDir, typed: &str, now_unix: u64) -> Shown {
    if !identity_lost(dir) {
        // Household task 3: with the node key lost or damaged, only LEAVE
        // does anything (the owner's answer 1a, 2026-12-11).
        if let Some(wrong) = node_key_lost(dir) {
            if !typed.trim().eq_ignore_ascii_case("leave") {
                return Shown::NodeKeyLost(wrong);
            }
            return match key_lost::leave(dir) {
                Ok(()) => Shown::Left,
                Err(e) => Shown::LeaveFailed(e.to_string()),
            };
        }
        return press_enter(dir, now_unix);
    }
    if !typed.trim().eq_ignore_ascii_case("new") {
        return Shown::IdentityLost;
    }
    let now = i64::try_from(now_unix)
        .ok()
        .and_then(|t| time::OffsetDateTime::from_unix_timestamp(t).ok())
        .unwrap_or_else(time::OffsetDateTime::now_utc);
    match tls::recreate_ca(dir, now) {
        Ok(fingerprint) => Shown::IdentityMade(fingerprint),
        Err(e) => Shown::Problem(e.to_string()),
    }
}

/// What a line shows after `LEAVE` ([`Shown::Left`]): the same until the
/// daemon has started over (its `node.json` is written again), then the new
/// node's first screen. Nothing typed meanwhile arms a code: a claim file
/// written before the daemon's first start would make that start not a first
/// one, and the new node would find its identity lost.
pub fn after_left(dir: &StateDir) -> Shown {
    if dir.exists(crate::boot::NODE_FILE) {
        initial(dir)
    } else {
        Shown::Left
    }
}

/// The daemon has marked the identity lost and the CA is not whole yet.
fn identity_lost(dir: &StateDir) -> bool {
    identity::is_marked(dir) && tls::ca_problem(dir).is_ok_and(|problem| problem.is_some())
}

/// What is wrong, if the daemon has marked the node key lost and it is still
/// lost or damaged (household task 3).
fn node_key_lost(dir: &StateDir) -> Option<String> {
    if !key_lost::is_marked(dir) {
        return None;
    }
    // A folder that cannot be read is shown, never taken for a whole key.
    match key_lost::problem(dir) {
        Ok(wrong) => wrong,
        Err(e) => Some(format!("the node key could not be checked: {e}")),
    }
}

pub fn ca_fingerprint(dir: &StateDir) -> Fingerprint {
    match dir.read(tls::CA_CERT) {
        Ok(Some(der)) => Fingerprint::Made(random::fingerprint(&der)),
        Ok(None) => Fingerprint::NotYet,
        Err(e) => Fingerprint::Unreadable(e.to_string()),
    }
}

/// `ip` if another machine could use it to reach the node.
pub fn shown_address(ip: IpAddr) -> Option<IpAddr> {
    (!ip.is_loopback() && !ip.is_unspecified()).then_some(ip)
}

/// TEST-NET-1 (RFC 5737): never a real host. Connecting a UDP socket sends
/// nothing; it only makes the kernel choose the route and the source address.
const PROBE: (Ipv4Addr, u16) = (Ipv4Addr::new(192, 0, 2, 1), 9);

/// The node's own address on the network it would use to reach another one,
/// or `None` with no route (no cable, no DHCP lease yet).
pub fn lan_address() -> Option<IpAddr> {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    socket.connect(PROBE).ok()?;
    shown_address(socket.local_addr().ok()?.ip())
}

/// Pairs of the fingerprint per line: 16 pairs are 47 columns.
const PAIRS_PER_LINE: usize = 16;

/// The second way in, on an unclaimed node (owner's answer 1a, 2026-12-11).
const JOIN_OFFER: &str =
    "\n  Already have a Rikuri household? To add this node to it, type JOIN\n  and press Enter.\n";

/// What the owner can do with the node key lost (the owner's answer 1a,
/// 2026-12-11).
const LEAVE_OFFER: &str = "\n  To make it a new node instead, type LEAVE and press Enter. It then\n  \
forgets your household, its certificate and the owner's password, and\n  \
starts over with no owner; its Bitcoin data is kept. Then add it again\n  \
with \"Add a node\" on another node of your household.\n";

fn render_join(s: &mut String, view: &JoinView) {
    s.push_str("  Joining your household. On a node of your household, open its page,\n");
    s.push_str("  choose \"Add a node\", and type this code there:\n\n");
    let _ = writeln!(s, "    Join code:  {}\n", view.code);
    match &view.check {
        None => s.push_str("  Both screens will then show a 6-digit check.\n"),
        Some(check) => {
            // Shown as two groups of three, as the host's page shows it; any
            // other text from the desk is shown as it came.
            if check.len() == 6 && check.bytes().all(|b| b.is_ascii_digit()) {
                let _ = writeln!(s, "    Check:  {} {}\n", &check[..3], &check[3..]);
            } else {
                let _ = writeln!(s, "    Check:  {check}\n");
            }
            s.push_str("  Confirm on the other node only if it shows the same check.\n");
        }
    }
    match &view.outcome {
        None => {}
        Some(JoinOutcome::Refused(why)) => {
            let _ = writeln!(s, "\n  The join was refused: {why}");
        }
        Some(JoinOutcome::Proven) => {
            s.push_str("\n  The other node proved the code.\n");
        }
        Some(JoinOutcome::Joined(name)) => {
            let _ = writeln!(
                s,
                "\n  This node installed the household; its name there is {name}."
            );
        }
        Some(JoinOutcome::Unnamed(name, why)) => {
            let _ = writeln!(
                s,
                "\n  This node installed the household; its name there is {name}.\n  \
                 It could not take that name and keeps its present one: {why}"
            );
        }
    }
    if matches!(
        view.outcome,
        Some(JoinOutcome::Joined(_) | JoinOutcome::Unnamed(..))
    ) {
        s.push_str("\n  Press Enter for this node's own screen.\n");
    } else {
        s.push_str("\n  Press Enter to stop joining; the code then stops working.\n");
    }
}

/// The whole screen, plain ASCII, at most 80 columns per line (a problem's
/// text aside, which the console wraps).
pub fn render(address: Option<IpAddr>, fingerprint: &Fingerprint, shown: &Shown) -> String {
    let mut s = String::new();
    s.push_str("Rikuri Node\n\n");
    match address {
        Some(IpAddr::V4(v4)) => {
            let _ = writeln!(s, "  Address:  http://{v4}");
        }
        Some(IpAddr::V6(v6)) => {
            let _ = writeln!(s, "  Address:  http://[{v6}]");
        }
        None => s.push_str(
            "  Address:  none yet. Connect the node to your router with a network cable.\n",
        ),
    }
    s.push('\n');
    // While the identity is lost, the certificate left (if any) is the lost
    // one: nothing to compare (repair 1, verifier nit 2).
    if !matches!(shown, Shown::IdentityLost) {
        s.push_str("  Certificate fingerprint (SHA-256), to compare with your browser's.\n");
        s.push_str("  It is not the claim code: never type it.\n");
        match fingerprint {
            Fingerprint::Made(fp) => {
                let pairs: Vec<&str> = fp.split(':').collect();
                for line in pairs.chunks(PAIRS_PER_LINE) {
                    let _ = writeln!(s, "    {}", line.join(":"));
                }
            }
            Fingerprint::NotYet => {
                s.push_str("    not made yet: the control plane makes it when it first starts.\n");
            }
            Fingerprint::Unreadable(why) => {
                let _ = writeln!(s, "    cannot be read: {why}");
            }
        }
    }
    s.push('\n');
    match shown {
        Shown::Prompt => {
            s.push_str("  Press Enter to show a claim code. Whoever types it on the setup page\n");
            s.push_str("  first becomes the node's owner.\n");
            s.push_str(JOIN_OFFER);
        }
        Shown::Code(code) => {
            let _ = writeln!(s, "  Claim code:  {}", code.formatted());
            s.push_str("  Type it on the setup page within 24 hours. It works once.\n");
            s.push_str("  Press Enter for a new code; this one then stops working.\n");
            s.push_str(JOIN_OFFER);
        }
        Shown::Claimed => {
            s.push_str("  This node has an owner. Sign in on the setup page with your password.\n");
            s.push_str("  Press Enter for a sign-in pass if the sign-in page makes you wait.\n");
        }
        Shown::Pass(pass) => {
            let _ = writeln!(s, "  Sign-in pass:  {}", pass.formatted());
            s.push_str("  Type it on the sign-in page with your password within 15 minutes.\n");
            s.push_str("  It lets you past the wait, once. Press Enter for a new pass;\n");
            s.push_str("  this one then stops working.\n");
        }
        Shown::IdentityLost => {
            s.push_str("  This node's certificate was lost, so it serves no pages. It makes\n");
            s.push_str("  no new one by itself: every device that installed the old one would\n");
            s.push_str("  then meet a stranger. If you did not expect this, stop and report it.\n");
            s.push_str("  To make a new certificate, type NEW and press Enter. Then install\n");
            s.push_str("  it again on each device, as at setup, and compare its fingerprint.\n");
        }
        Shown::IdentityMade(fingerprint) => {
            s.push_str("  A new certificate was made. Its fingerprint (SHA-256):\n");
            let pairs: Vec<&str> = fingerprint.split(':').collect();
            for line in pairs.chunks(PAIRS_PER_LINE) {
                let _ = writeln!(s, "    {}", line.join(":"));
            }
            s.push_str("  The node starts again within a few seconds. Open its address in a\n");
            s.push_str("  browser and install it again on each device, as at setup.\n");
        }
        Shown::NodeKeyLost(wrong) => {
            s.push_str("  This node's household key was lost or damaged, so it serves no pages.\n");
            s.push_str("  It makes no new key by itself: your other nodes know this node by\n");
            s.push_str("  its key. If you did not expect this, stop and report it.\n");
            let _ = writeln!(s, "  What is wrong: {wrong}");
            s.push_str(LEAVE_OFFER);
        }
        Shown::Left => {
            s.push_str("  This node left its household. It starts again as a new node within a\n");
            s.push_str("  few seconds, with no owner and a new certificate. To add it back,\n");
            s.push_str(
                "  type JOIN on this screen, then choose \"Add a node\" on a node of your\n",
            );
            s.push_str("  household. Press Enter to see this node's screen again.\n");
        }
        Shown::LeaveFailed(why) => {
            s.push_str("  This node could not leave its household, and still serves no pages.\n");
            s.push_str("  To try again, type LEAVE and press Enter.\n");
            let _ = writeln!(s, "  {why}");
        }
        Shown::Problem(why) => {
            s.push_str("  A code could not be armed. Press Enter to try again.\n");
            let _ = writeln!(s, "  {why}");
        }
        Shown::Join(view) => render_join(&mut s, view),
        Shown::JoinProblem(why) => {
            s.push_str("  This node could not start joining your household. Press Enter to\n");
            s.push_str("  go back; type JOIN to try again.\n");
            let _ = writeln!(s, "  {why}");
        }
        Shown::DrillStarted => {
            s.push_str("  The update drill is starting on this screen. When you leave it,\n");
            s.push_str("  this screen comes back.\n");
        }
        Shown::DrillProblem(why) => {
            s.push_str("  The update drill could not be started. Type DRILL to try again.\n");
            let _ = writeln!(s, "  {why}");
        }
    }
    s.push('\n');
    s
}

#[cfg(test)]
mod tests {
    use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

    use super::*;
    use crate::claim::{self, Attempt};
    use crate::owner;
    use crate::random;
    use crate::state::StateDir;
    use crate::state::testing::Scratch;
    use crate::tls;

    const NOW: u64 = 1_800_000_000;
    const FP: &str = "00:11:22:33:44:55:66:77:88:99:AA:BB:CC:DD:EE:FF:\
                      F0:E1:D2:C3:B4:A5:96:87:78:69:5A:4B:3C:2D:1E:0F";
    const LAN: IpAddr = IpAddr::V4(Ipv4Addr::new(192, 168, 1, 20));

    fn open() -> (Scratch, StateDir) {
        let scratch = Scratch::new();
        let dir = StateDir::open(&scratch.0).unwrap();
        (scratch, dir)
    }

    fn claimed(dir: &StateDir) {
        dir.write(owner::FILE, b"{}").unwrap();
    }

    fn made() -> Fingerprint {
        Fingerprint::Made(FP.to_owned())
    }

    // ---- what the screen does ---------------------------------------------

    #[test]
    fn the_first_screen_arms_nothing() {
        let (_scratch, dir) = open();
        assert!(matches!(initial(&dir), Shown::Prompt));
        assert_eq!(
            claim::load(&dir).unwrap(),
            None,
            "a code was armed with no key press"
        );
        claimed(&dir);
        assert!(matches!(initial(&dir), Shown::Claimed));
    }

    #[test]
    fn enter_on_an_unclaimed_node_arms_a_code_that_the_api_accepts() {
        let (_scratch, dir) = open();
        let Shown::Code(code) = press_enter(&dir, NOW) else {
            panic!("no code shown");
        };
        let (verdict, _) = claim::attempt(&dir, &code.formatted(), NOW + 1).unwrap();
        assert_eq!(verdict, Attempt::Accepted);
    }

    #[test]
    fn enter_again_retires_the_code_on_the_screen_for_a_new_one() {
        let (_scratch, dir) = open();
        let Shown::Code(first) = press_enter(&dir, NOW) else {
            panic!("no first code");
        };
        let Shown::Code(second) = press_enter(&dir, NOW + 1) else {
            panic!("no second code");
        };
        let (old, _) = claim::attempt(&dir, &first.formatted(), NOW + 2).unwrap();
        assert_ne!(old, Attempt::Accepted, "the old code still works");
        let (new, _) = claim::attempt(&dir, &second.formatted(), NOW + 2).unwrap();
        assert_eq!(new, Attempt::Accepted);
    }

    // #186 H7: on a claimed node, Enter arms a sign-in pass, never a claim
    // code; the file keeps only its hash.
    #[test]
    fn enter_on_a_claimed_node_shows_a_sign_in_pass_and_arms_no_claim() {
        let (_scratch, dir) = open();
        claimed(&dir);
        let Shown::Pass(first) = press_enter(&dir, NOW) else {
            panic!("no sign-in pass shown");
        };
        assert_eq!(claim::load(&dir).unwrap(), None);
        let file = crate::pass::load(&dir).unwrap().unwrap();
        let raw = claim::normalize(&first.formatted());
        let on_disk = String::from_utf8(dir.read(crate::pass::FILE).unwrap().unwrap()).unwrap();
        assert!(!on_disk.contains(&raw), "the pass in clear on disk");
        assert_eq!(file.expires_unix, NOW + crate::pass::LIFETIME_SECS);
        assert!(
            crate::pass::check(&dir, &first.formatted(), NOW + 1)
                .unwrap()
                .is_some()
        );

        let Shown::Pass(second) = press_enter(&dir, NOW + 2) else {
            panic!("no second pass shown");
        };
        assert!(
            crate::pass::check(&dir, &first.formatted(), NOW + 3)
                .unwrap()
                .is_none(),
            "a new pass replaces the old"
        );
        assert!(
            crate::pass::check(&dir, &second.formatted(), NOW + 3)
                .unwrap()
                .is_some()
        );
    }

    #[test]
    fn enter_on_an_unclaimed_node_arms_no_sign_in_pass() {
        let (_scratch, dir) = open();
        assert!(matches!(press_enter(&dir, NOW), Shown::Code(_)));
        assert_eq!(crate::pass::load(&dir).unwrap(), None);
    }

    #[test]
    fn a_code_that_cannot_be_armed_is_shown_as_a_problem_not_a_code() {
        let (_scratch, dir) = open();
        // A folder where the claim file goes: the write fails.
        std::fs::create_dir(dir.path(claim::FILE)).unwrap();
        let Shown::Problem(why) = press_enter(&dir, NOW) else {
            panic!("a failed arm was not shown as a problem");
        };
        assert!(why.contains(claim::FILE), "{why}");
    }

    #[test]
    fn the_fingerprint_is_the_ca_certificates_once_it_exists() {
        let (_scratch, dir) = open();
        assert!(matches!(ca_fingerprint(&dir), Fingerprint::NotYet));
        dir.write(tls::CA_CERT, b"not really DER").unwrap();
        let Fingerprint::Made(shown) = ca_fingerprint(&dir) else {
            panic!("no fingerprint");
        };
        assert_eq!(shown, random::fingerprint(b"not really DER"));
    }

    #[test]
    fn a_fingerprint_that_cannot_be_read_says_so() {
        let (_scratch, dir) = open();
        std::fs::create_dir(dir.path(tls::CA_CERT)).unwrap();
        assert!(matches!(ca_fingerprint(&dir), Fingerprint::Unreadable(_)));
    }

    #[test]
    fn only_an_address_another_machine_could_use_is_shown() {
        assert_eq!(shown_address(LAN), Some(LAN));
        let v6 = IpAddr::V6(Ipv6Addr::new(0xfd00, 0, 0, 0, 0, 0, 0, 7));
        assert_eq!(shown_address(v6), Some(v6));
        for none in [
            IpAddr::V4(Ipv4Addr::LOCALHOST),
            IpAddr::V4(Ipv4Addr::UNSPECIFIED),
            IpAddr::V6(Ipv6Addr::LOCALHOST),
            IpAddr::V6(Ipv6Addr::UNSPECIFIED),
        ] {
            assert_eq!(shown_address(none), None, "{none}");
        }
    }

    // ---- what the screen says ---------------------------------------------

    #[test]
    fn the_screen_shows_the_address_as_a_browser_would_open_it() {
        let text = render(Some(LAN), &made(), &Shown::Prompt);
        assert!(text.contains("http://192.168.1.20"), "{text}");
        let v6 = IpAddr::V6(Ipv6Addr::new(0xfd00, 0, 0, 0, 0, 0, 0, 7));
        let text = render(Some(v6), &made(), &Shown::Prompt);
        assert!(text.contains("http://[fd00::7]"), "{text}");
    }

    #[test]
    fn with_no_address_the_screen_says_to_connect_the_cable() {
        let text = render(None, &made(), &Shown::Prompt);
        assert!(text.contains("none yet"), "{text}");
        assert!(text.contains("network cable"), "{text}");
        assert!(!text.contains("http://"), "{text}");
    }

    #[test]
    fn the_whole_fingerprint_is_shown_on_two_lines_that_fit() {
        let text = render(Some(LAN), &made(), &Shown::Prompt);
        let (first, second) = FP.split_at(48);
        let first = first.trim_end_matches(':');
        assert!(text.lines().any(|l| l.trim() == first), "{text}");
        assert!(text.lines().any(|l| l.trim() == second), "{text}");
    }

    #[test]
    fn a_missing_or_unreadable_fingerprint_says_why() {
        let text = render(Some(LAN), &Fingerprint::NotYet, &Shown::Prompt);
        assert!(text.contains("not made yet"), "{text}");
        let text = render(
            Some(LAN),
            &Fingerprint::Unreadable("ca.crt.der: denied".to_owned()),
            &Shown::Prompt,
        );
        assert!(text.contains("cannot be read"), "{text}");
        assert!(text.contains("ca.crt.der: denied"), "{text}");
    }

    // 2026-11-26 (claim-code-clarity): the owner typed the fingerprint as the
    // claim code. Every screen says it is compared, never typed.
    #[test]
    fn every_screen_says_the_fingerprint_is_not_the_claim_code() {
        let (_scratch, dir) = open();
        let Shown::Code(code) = press_enter(&dir, NOW) else {
            panic!("no code");
        };
        for shown in [
            Shown::Prompt,
            Shown::Code(code),
            Shown::Claimed,
            Shown::Problem("x".to_owned()),
        ] {
            let text = render(Some(LAN), &made(), &shown);
            assert!(text.contains("not the claim code"), "{text}");
            assert!(text.contains("never type it"), "{text}");
        }
    }

    #[test]
    fn the_prompt_offers_a_code_and_shows_none() {
        let text = render(Some(LAN), &made(), &Shown::Prompt);
        assert!(text.contains("Press Enter"), "{text}");
        assert!(!text.contains("Claim code:"), "{text}");
    }

    #[test]
    fn a_code_is_shown_with_its_lifetime_and_what_enter_does_next() {
        let (_scratch, dir) = open();
        let Shown::Code(code) = press_enter(&dir, NOW) else {
            panic!("no code");
        };
        let formatted = code.formatted();
        let text = render(Some(LAN), &made(), &Shown::Code(code));
        assert!(
            text.contains(&format!("Claim code:  {formatted}")),
            "{text}"
        );
        assert!(text.contains("24 hours"), "{text}");
        assert!(text.contains("stops working"), "{text}");
    }

    // #186 H7: a claimed node offers a sign-in pass, never a claim code.
    #[test]
    fn a_claimed_node_offers_a_sign_in_pass_and_no_code() {
        let text = render(Some(LAN), &made(), &Shown::Claimed);
        assert!(text.contains("has an owner"), "{text}");
        assert!(text.contains("Press Enter for a sign-in pass"), "{text}");
        assert!(!text.contains("Claim code:"), "{text}");
    }

    #[test]
    fn a_pass_is_shown_with_how_long_and_how_often_it_works() {
        let (_scratch, dir) = open();
        claimed(&dir);
        let Shown::Pass(pass) = press_enter(&dir, NOW) else {
            panic!("no sign-in pass shown");
        };
        let formatted = pass.formatted();
        let text = render(Some(LAN), &made(), &Shown::Pass(pass));
        assert!(
            text.contains(&format!("Sign-in pass:  {formatted}")),
            "{text}"
        );
        assert!(text.contains("15 minutes"), "{text}");
        assert!(text.contains("with your password"), "{text}");
        assert!(!text.contains("Claim code:"), "{text}");
    }

    #[test]
    fn a_problem_is_shown_in_full() {
        let text = render(Some(LAN), &made(), &Shown::Problem("disk full".to_owned()));
        assert!(text.contains("could not be armed"), "{text}");
        assert!(text.contains("disk full"), "{text}");
    }

    #[test]
    fn every_screen_is_plain_ascii_that_fits_eighty_columns() {
        let (_scratch, dir) = open();
        let Shown::Code(code) = press_enter(&dir, NOW) else {
            panic!("no code");
        };
        let v6 = IpAddr::V6(Ipv6Addr::new(
            0xfd00, 0xabcd, 0xef01, 0x2345, 0x6789, 0xabcd, 0xef01, 0x2345,
        ));
        for (address, fingerprint, shown) in [
            (Some(LAN), made(), Shown::Prompt),
            (Some(v6), made(), Shown::Code(code)),
            (None, Fingerprint::NotYet, Shown::Claimed),
            (None, made(), Shown::Problem("x".to_owned())),
        ] {
            let text = render(address, &fingerprint, &shown);
            assert!(text.is_ascii(), "{text}");
            for line in text.lines() {
                assert!(line.len() <= 80, "{} columns: {line}", line.len());
            }
            // The screen is tty1, what the monitor shows by itself (owner
            // directive 11, 2026-12-11): no key combination to go anywhere.
            assert!(!text.contains("Ctrl+Alt"), "{text}");
        }
    }

    // ---- #186 H8: the identity lost ---------------------------------------

    /// A node that started before and lost its CA key, as the daemon marks it.
    fn lost(dir: &StateDir) -> String {
        let names = crate::names::Names::new(["rikuri01.local"]).unwrap();
        let old = tls::load_or_create(dir, &names, None, time::OffsetDateTime::now_utc()).unwrap();
        assert!(dir.remove(tls::CA_KEY).unwrap());
        crate::identity::mark_lost(dir, "the CA key").unwrap();
        old.ca_fingerprint
    }

    #[test]
    fn a_lost_identity_is_the_first_thing_shown_claimed_or_not() {
        for owner in [false, true] {
            let (_scratch, dir) = open();
            if owner {
                claimed(&dir);
            }
            lost(&dir);
            assert!(
                matches!(initial(&dir), Shown::IdentityLost),
                "owner {owner}"
            );
            assert!(
                matches!(line(&dir, "", NOW), Shown::IdentityLost),
                "Enter alone makes nothing (owner {owner})"
            );
            assert!(!dir.exists(tls::CA_KEY));
            assert_eq!(claim::load(&dir).unwrap(), None, "no claim code armed");
            assert_eq!(crate::pass::load(&dir).unwrap(), None, "no pass armed");
        }
    }

    #[test]
    fn typing_new_makes_a_new_ca_and_shows_its_fingerprint() {
        for typed in ["NEW", "new\n", "  New  "] {
            let (_scratch, dir) = open();
            claimed(&dir);
            let old = lost(&dir);
            let Shown::IdentityMade(fp) = line(&dir, typed, NOW) else {
                panic!("{typed:?}: no new CA");
            };
            assert_ne!(fp, old, "{typed:?}");
            assert!(
                dir.exists(tls::CA_KEY) && dir.exists(tls::CA_CERT),
                "{typed:?}"
            );
            let Fingerprint::Made(on_disk) = ca_fingerprint(&dir) else {
                panic!("{typed:?}: no CA on disk");
            };
            assert_eq!(fp, on_disk);
        }
    }

    #[test]
    fn anything_but_new_makes_nothing() {
        for typed in ["", "y", "yes", "NEW CA", "renew", "N E W"] {
            let (_scratch, dir) = open();
            lost(&dir);
            assert!(
                matches!(line(&dir, typed, NOW), Shown::IdentityLost),
                "{typed:?}"
            );
            assert!(!dir.exists(tls::CA_KEY), "{typed:?}");
        }
    }

    #[test]
    fn the_mark_alone_shows_nothing_once_the_ca_is_whole() {
        let (_scratch, dir) = open();
        claimed(&dir);
        lost(&dir);
        tls::recreate_ca(&dir, time::OffsetDateTime::now_utc()).unwrap();
        assert!(matches!(initial(&dir), Shown::Claimed));
        assert!(
            matches!(line(&dir, "NEW", NOW), Shown::Pass(_)),
            "a whole CA is never replaced"
        );
    }

    #[test]
    fn the_lost_screen_says_what_happened_and_what_new_costs() {
        let text = render(
            Some(LAN),
            &Fingerprint::Unreadable("gone".to_owned()),
            &Shown::IdentityLost,
        );
        assert!(text.contains("certificate was lost"), "{text}");
        assert!(text.contains("type NEW"), "{text}");
        assert!(text.contains("install"), "{text}");
        assert!(!text.contains("Claim code:"), "{text}");
        assert!(!text.contains("Sign-in pass:"), "{text}");
    }

    #[test]
    fn the_new_ca_is_shown_with_its_fingerprint_and_what_to_do() {
        let text = render(Some(LAN), &made(), &Shown::IdentityMade(FP.to_owned()));
        assert!(text.contains("new certificate"), "{text}");
        assert!(text.contains("00:11:22:33"), "{text}");
        assert!(text.contains("install it again"), "{text}");
    }

    // ---- household task 3: the node key lost or damaged --------------------

    /// A node in a household whose node key is gone, as the daemon marks it.
    fn key_gone(dir: &StateDir) {
        dir.write(crate::household::FILE, b"{}").unwrap();
        crate::key_lost::mark_lost(dir, "node-key.der is missing").unwrap();
    }

    #[test]
    fn a_lost_node_key_is_the_first_thing_shown_and_nothing_typed_arms_anything() {
        for owner in [false, true] {
            let (_scratch, dir) = open();
            if owner {
                claimed(&dir);
            }
            key_gone(&dir);
            let Shown::NodeKeyLost(wrong) = initial(&dir) else {
                panic!("owner {owner}: not shown");
            };
            assert_eq!(Some(wrong), crate::key_lost::problem(&dir).unwrap());
            for typed in ["", "NEW", "JOIN", "yes"] {
                assert!(
                    matches!(line(&dir, typed, NOW), Shown::NodeKeyLost(_)),
                    "{typed:?} (owner {owner})"
                );
                assert!(!wants_join(&dir, typed), "{typed:?} (owner {owner})");
            }
            assert_eq!(claim::load(&dir).unwrap(), None, "no claim code armed");
            assert_eq!(crate::pass::load(&dir).unwrap(), None, "no pass armed");
            assert!(!dir.exists(crate::node_key::FILE), "no key made");
        }
    }

    #[test]
    fn a_folder_that_cannot_be_read_is_shown_never_taken_for_a_whole_key() {
        let (scratch, dir) = open();
        crate::key_lost::mark_lost(&dir, "node-key.der is missing").unwrap();
        std::fs::create_dir(scratch.0.join(crate::household::FILE)).unwrap();
        let Shown::NodeKeyLost(wrong) = initial(&dir) else {
            panic!("an unreadable registry was taken for a whole key");
        };
        assert!(
            wrong.starts_with("the node key could not be checked: "),
            "{wrong}"
        );
        assert!(!wants_join(&dir, "JOIN"));
    }

    // The screen agrees with the daemon: until the daemon has found the key
    // lost and serves its answer (the mark), the screen shows what it shows.
    #[test]
    fn the_screen_shows_a_lost_key_only_once_the_daemon_has_marked_it() {
        let (_scratch, dir) = open();
        dir.write(crate::household::FILE, b"{}").unwrap();
        assert!(matches!(initial(&dir), Shown::Prompt));
        crate::key_lost::mark_lost(&dir, "node-key.der is missing").unwrap();
        assert!(matches!(initial(&dir), Shown::NodeKeyLost(_)));
    }

    #[test]
    fn the_key_mark_alone_shows_nothing_once_the_key_is_whole() {
        let (_scratch, dir) = open();
        crate::key_lost::mark_lost(&dir, "was damaged").unwrap();
        crate::node_key::ensure(&dir).unwrap();
        assert!(matches!(initial(&dir), Shown::Prompt));
        assert!(wants_join(&dir, "JOIN"));
    }

    // Changed with the owner's answer 1a (2026-12-11): the screen now offers
    // LEAVE, and nothing else. It was `..._and_offers_nothing`.
    #[test]
    fn the_lost_key_screen_says_what_happened_and_offers_leave_only() {
        let text = render(
            Some(LAN),
            &made(),
            &Shown::NodeKeyLost("node-key.der is missing".to_owned()),
        );
        assert!(text.contains("household key was lost or damaged"), "{text}");
        assert!(
            text.contains("What is wrong: node-key.der is missing"),
            "{text}"
        );
        assert!(!text.contains("Claim code:"), "{text}");
        assert!(!text.contains("Press Enter"), "{text}");
        assert!(!text.contains("JOIN"), "{text}");
        for said in [
            "type LEAVE",
            "forgets your household",
            "owner's password",
            "Bitcoin data is kept",
            "Add a node",
        ] {
            assert!(text.contains(said), "{said}: {text}");
        }
    }

    /// The names left in the folder, `.lock` files aside.
    fn left_in(dir: &StateDir) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(dir.root())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|n| !n.ends_with(".lock"))
            .collect();
        names.sort();
        names
    }

    #[test]
    fn leave_at_the_lost_key_screen_forgets_the_household_and_says_what_comes_next() {
        for typed in ["LEAVE", "leave", "  Leave \n"] {
            let (_scratch, dir) = open();
            claimed(&dir);
            tls::load_or_create(
                &dir,
                &crate::names::Names::new(["rikuri01.local"]).unwrap(),
                None,
                time::OffsetDateTime::now_utc(),
            )
            .unwrap();
            key_gone(&dir);
            assert!(matches!(line(&dir, typed, NOW), Shown::Left), "{typed:?}");
            assert_eq!(left_in(&dir), Vec::<String>::new(), "{typed:?}");
            assert!(!owner::exists(&dir));
            // The daemon starts over; until then the screen shows the prompt
            // of a new node.
            assert!(matches!(initial(&dir), Shown::Prompt), "{typed:?}");
        }
    }

    #[test]
    fn leave_does_nothing_unless_the_node_key_is_lost() {
        // A claimed node with its key whole: LEAVE is any line, Enter.
        let (_scratch, dir) = open();
        claimed(&dir);
        crate::node_key::ensure(&dir).unwrap();
        dir.write(crate::household::FILE, b"{}").unwrap();
        let before = left_in(&dir);
        assert!(matches!(line(&dir, "LEAVE", NOW), Shown::Pass(_)));
        assert!(owner::exists(&dir));
        assert!(dir.exists(crate::household::FILE));
        assert!(dir.exists(crate::node_key::FILE));
        assert!(
            left_in(&dir)
                .iter()
                .all(|n| before.contains(n) || n == crate::pass::FILE)
        );
        // The key lost but the daemon has not marked it: still nothing.
        let (_s, unmarked) = open();
        claimed(&unmarked);
        unmarked.write(crate::household::FILE, b"{}").unwrap();
        assert!(matches!(line(&unmarked, "LEAVE", NOW), Shown::Pass(_)));
        assert!(owner::exists(&unmarked));
        // With the identity lost, LEAVE is not NEW and does nothing.
        let (_s, ca_lost) = open();
        lost(&ca_lost);
        key_gone(&ca_lost);
        assert!(matches!(line(&ca_lost, "LEAVE", NOW), Shown::IdentityLost));
        assert!(ca_lost.exists(crate::household::FILE));
    }

    #[test]
    fn after_leave_nothing_typed_arms_a_code_until_the_daemon_has_started_over() {
        let (_scratch, dir) = open();
        claimed(&dir);
        key_gone(&dir);
        assert!(matches!(line(&dir, "LEAVE", NOW), Shown::Left));
        for _ in 0..3 {
            assert!(matches!(after_left(&dir), Shown::Left));
        }
        assert_eq!(left_in(&dir), Vec::<String>::new(), "nothing written");
        // The daemon has booted the new node.
        dir.write(crate::boot::NODE_FILE, b"{}").unwrap();
        assert!(matches!(after_left(&dir), Shown::Prompt));
    }

    #[test]
    fn a_leave_that_fails_is_shown_and_can_be_typed_again() {
        let (scratch, dir) = open();
        claimed(&dir);
        key_gone(&dir);
        // Something in the folder that is not a file: never in a real one.
        std::fs::create_dir(scratch.0.join("in-the-way")).unwrap();
        let Shown::LeaveFailed(why) = line(&dir, "LEAVE", NOW) else {
            panic!("a failed leave was not shown");
        };
        assert!(why.contains("in-the-way"), "{why}");
        // The leave is unfinished: the screen still shows the lost key.
        assert!(matches!(initial(&dir), Shown::NodeKeyLost(_)));
        std::fs::remove_dir(scratch.0.join("in-the-way")).unwrap();
        assert!(matches!(line(&dir, "LEAVE", NOW), Shown::Left));
        assert_eq!(left_in(&dir), Vec::<String>::new());
    }

    #[test]
    fn the_left_and_failed_screens_say_what_happened_and_what_to_do() {
        let left = render(Some(LAN), &made(), &Shown::Left);
        for said in [
            "left its household",
            "new node",
            "JOIN",
            "Add a node",
            "Press Enter",
        ] {
            assert!(left.contains(said), "{said}: {left}");
        }
        let failed = render(
            Some(LAN),
            &made(),
            &Shown::LeaveFailed("disk full".to_owned()),
        );
        for said in ["could not leave", "disk full", "type LEAVE"] {
            assert!(failed.contains(said), "{said}: {failed}");
        }
        for text in [left, failed] {
            assert!(text.is_ascii(), "{text}");
            assert!(text.lines().all(|l| l.len() <= 80), "{text}");
            assert!(!text.contains("Ctrl+Alt"), "{text}");
        }
    }

    // ---- household task 3: JOIN at the screen (owner's answer 1a) ---------

    fn joining(check: Option<&str>, outcome: Option<JoinOutcome>) -> Shown {
        Shown::Join(JoinView {
            code: "1234-5678".to_owned(),
            check: check.map(str::to_owned),
            outcome,
        })
    }

    #[test]
    fn join_is_asked_only_on_an_unclaimed_node_with_its_identity_whole() {
        let (_scratch, dir) = open();
        for typed in ["JOIN\n", "join", "  Join  \n"] {
            assert!(wants_join(&dir, typed), "{typed:?}");
        }
        for typed in ["", "\n", "JOINT", "JO IN", "join now", "NEW"] {
            assert!(!wants_join(&dir, typed), "{typed:?}");
        }
        claimed(&dir);
        assert!(!wants_join(&dir, "JOIN"), "a claimed node never joins");
    }

    #[test]
    fn join_is_not_asked_while_the_identity_is_lost() {
        let (_scratch, dir) = open();
        let _ = lost(&dir);
        assert!(!wants_join(&dir, "JOIN"));
    }

    fn view(shown: &Shown) -> JoinView {
        match shown {
            Shown::Join(view) => view.clone(),
            other => panic!("not the join screen: {other:?}"),
        }
    }

    fn problem(shown: &Shown) -> String {
        match shown {
            Shown::JoinProblem(why) => why.clone(),
            other => panic!("not a join problem: {other:?}"),
        }
    }

    #[test]
    fn the_desks_lines_build_the_join_screen() {
        use crate::join_desk::Screen;
        let shown = on_desk(Shown::Prompt, Screen::Code("1234-5678".to_owned()));
        assert_eq!(view(&shown), view(&joining(None, None)));
        let shown = on_desk(shown, Screen::Check("012345".to_owned()));
        assert_eq!(view(&shown), view(&joining(Some("012345"), None)));
        let shown = on_desk(
            shown,
            Screen::Refused("the code is wrong; 4 tries left".to_owned()),
        );
        assert_eq!(
            view(&shown),
            view(&joining(
                Some("012345"),
                Some(JoinOutcome::Refused(
                    "the code is wrong; 4 tries left".to_owned()
                ))
            ))
        );
        // A new attempt's check replaces the last outcome.
        let shown = on_desk(shown, Screen::Check("999999".to_owned()));
        assert_eq!(view(&shown), view(&joining(Some("999999"), None)));
        let shown = on_desk(shown, Screen::Proven);
        assert_eq!(
            view(&shown),
            view(&joining(Some("999999"), Some(JoinOutcome::Proven)))
        );
        let joined = on_desk(shown, Screen::Joined("rikuri02".to_owned()));
        assert_eq!(
            view(&joined),
            view(&joining(
                Some("999999"),
                Some(JoinOutcome::Joined("rikuri02".to_owned()))
            ))
        );
        assert_eq!(
            Screen::parse("joined rikuri02\n"),
            Some(Screen::Joined("rikuri02".to_owned()))
        );
        assert_eq!(
            Screen::Joined("rikuri02".to_owned()).line(),
            "joined rikuri02"
        );
        // A refusal before any code (the desk could not arm one) is a problem.
        assert_eq!(
            problem(&on_desk(
                Shown::Prompt,
                Screen::Refused("this node's clock could not be read".to_owned())
            )),
            "this node's clock could not be read"
        );
        // A check or an outcome with no code shown is not trusted as one.
        let _ = problem(&on_desk(Shown::Prompt, Screen::Check("123456".to_owned())));
        let _ = problem(&on_desk(Shown::Prompt, Screen::Proven));
    }

    #[test]
    fn the_prompt_offers_join_on_an_unclaimed_node_only() {
        let (_scratch, dir) = open();
        let code = press_enter(&dir, NOW);
        assert!(matches!(code, Shown::Code(_)));
        for shown in [Shown::Prompt, code] {
            let text = render(Some(LAN), &made(), &shown);
            assert!(text.contains("type JOIN"), "{text}");
        }
        for shown in [Shown::Claimed, Shown::IdentityLost] {
            let text = render(Some(LAN), &made(), &shown);
            assert!(!text.contains("JOIN"), "{text}");
        }
    }

    #[test]
    fn the_join_screen_shows_the_code_the_check_and_how_it_ended() {
        let text = render(Some(LAN), &made(), &joining(None, None));
        assert!(text.contains("Join code:  1234-5678"), "{text}");
        assert!(text.contains("Add a node"), "{text}");
        assert!(text.contains("Press Enter to stop joining"), "{text}");
        assert!(!text.contains("Check:"), "{text}");
        assert!(!text.contains("Claim code:"), "{text}");

        let text = render(Some(LAN), &made(), &joining(Some("012345"), None));
        assert!(text.contains("Check:  012 345"), "{text}");
        assert!(text.contains("only if"), "{text}");

        let refused = JoinOutcome::Refused("the code is wrong; 4 tries left".to_owned());
        let text = render(Some(LAN), &made(), &joining(Some("012345"), Some(refused)));
        assert!(
            text.contains("refused: the code is wrong; 4 tries left"),
            "{text}"
        );

        let text = render(
            Some(LAN),
            &made(),
            &joining(Some("012345"), Some(JoinOutcome::Proven)),
        );
        assert!(text.contains("proved the code"), "{text}");

        let text = render(
            Some(LAN),
            &made(),
            &joining(
                Some("012345"),
                Some(JoinOutcome::Joined("rikuri02".to_owned())),
            ),
        );
        assert!(
            text.contains("installed the household; its name there is rikuri02."),
            "{text}"
        );
        assert!(!text.contains("proved the code"), "{text}");

        let text = render(
            Some(LAN),
            &made(),
            &Shown::JoinProblem("no daemon".to_owned()),
        );
        assert!(text.contains("could not start joining"), "{text}");
        assert!(text.contains("no daemon"), "{text}");
        assert!(text.contains("Press Enter"), "{text}");
    }

    #[test]
    fn every_join_screen_is_plain_ascii_that_fits_eighty_columns() {
        for shown in [
            joining(None, None),
            joining(Some("012345"), None),
            joining(Some("012345"), Some(JoinOutcome::Proven)),
            joining(
                Some("012345"),
                Some(JoinOutcome::Joined("rikuri99".to_owned())),
            ),
            joining(Some("012345"), Some(JoinOutcome::Refused("x".to_owned()))),
            Shown::JoinProblem("x".to_owned()),
        ] {
            let text = render(Some(LAN), &made(), &shown);
            assert!(text.is_ascii(), "{text}");
            for line in text.lines() {
                assert!(line.len() <= 80, "{} columns: {line}", line.len());
            }
        }
    }
}
