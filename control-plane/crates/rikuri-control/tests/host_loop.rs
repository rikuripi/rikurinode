//! The loop that hosts `rikuri.local`, end to end on loopback: two nodes,
//! each with its real HTTPS listener (at 127.0.0.1 and 127.0.0.2, one
//! port), its heartbeats, its election and its responder on `lo` (a test
//! port for the group). The clock is a shared counter the test moves, so
//! the 90-second silence passes at once.
//! Record: docs/build-records/2026-12-13-household-t4b-election.md

mod common;

#[cfg(test)]
mod tests {
    use std::net::{IpAddr, Ipv4Addr, SocketAddr};
    use std::sync::Arc;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::Duration;

    use base64ct::{Base64, Encoding};
    use rikuri_control::election::SILENT_AFTER;
    use rikuri_control::host_loop::{self, Setup};
    use rikuri_control::household::{self, Member, RegistryFile};
    use rikuri_control::node_id;
    use rikuri_control::node_key::{self, NodeKey};
    use rikuri_control::peer_link::PeerDesk;
    use rikuri_control::responder::{ANNOUNCEMENTS, Link, PROBES, Timing, open};
    use rikuri_control::state::StateDir;
    use rikuri_control::{api_router, serve_tls_with_peers};
    use tokio::net::{TcpListener, UdpSocket};
    use tokio::sync::watch;
    use tokio::task::JoinHandle;
    use tokio::time::{Instant, sleep, timeout};

    use super::common::{Node as Daemon, PASSWORD, Req, Scratch, boot_only, claim, ok};

    const UUIDS: [&str; 2] = [
        "11111111-1111-4111-8111-111111111111",
        "22222222-2222-4222-8222-222222222222",
    ];
    const T: u64 = 2_000_000_000;
    /// The address the single-node tests answer with (`first`).
    const OURS: [u8; 4] = [127, 0, 0, 1];

    // One clock per test: the tests of this file run side by side.
    static TWO: AtomicU64 = AtomicU64::new(T);
    static ALONE: AtomicU64 = AtomicU64::new(T);
    static NOWHERE: AtomicU64 = AtomicU64::new(T);
    static CLAIMED: AtomicU64 = AtomicU64::new(T);
    static HEALED: AtomicU64 = AtomicU64::new(T);
    static GATED: AtomicU64 = AtomicU64::new(T);
    static LATE: AtomicU64 = AtomicU64::new(T);

    fn late() -> Option<u64> {
        Some(LATE.load(Ordering::SeqCst))
    }

    fn gated() -> Option<u64> {
        Some(GATED.load(Ordering::SeqCst))
    }

    fn healed() -> Option<u64> {
        Some(HEALED.load(Ordering::SeqCst))
    }

    fn two() -> Option<u64> {
        Some(TWO.load(Ordering::SeqCst))
    }
    fn alone() -> Option<u64> {
        Some(ALONE.load(Ordering::SeqCst))
    }
    fn nowhere() -> Option<u64> {
        Some(NOWHERE.load(Ordering::SeqCst))
    }
    fn claimed() -> Option<u64> {
        Some(CLAIMED.load(Ordering::SeqCst))
    }

    fn first() -> Option<Ipv4Addr> {
        Some(Ipv4Addr::new(127, 0, 0, 1))
    }
    fn second() -> Option<Ipv4Addr> {
        Some(Ipv4Addr::new(127, 0, 0, 2))
    }
    fn no_address() -> Option<Ipv4Addr> {
        None
    }
    fn lo() -> std::io::Result<Vec<Link>> {
        Ok(vec![Link {
            name: "lo".to_owned(),
            index: 1,
        }])
    }
    fn loopback(member: &Member) -> String {
        format!("127.0.0.{}", member.joined)
    }

    struct Node {
        _scratch: Scratch,
        desk: Arc<PeerDesk>,
    }

    /// `n` current nodes in one registry; `None` writes no registry.
    fn house(n: usize, registered: bool, clock: fn() -> Option<u64>) -> Vec<Node> {
        let made: Vec<(Scratch, StateDir, NodeKey)> = (0..n)
            .map(|_| {
                let scratch = Scratch::new();
                std::fs::create_dir_all(&scratch.0).unwrap();
                let dir = StateDir::open(&scratch.0).unwrap();
                let key = node_key::ensure(&dir).unwrap().0;
                (scratch, dir, key)
            })
            .collect();
        let nodes: Vec<Member> = made
            .iter()
            .enumerate()
            .map(|(i, (_, _, key))| Member {
                uuid: UUIDS[i].to_owned(),
                name: format!("node{}", i + 1),
                key: Base64::encode_string(key.public()),
                joined: (i + 1) as u32,
                removed: false,
                pending: false,
            })
            .collect();
        made.into_iter()
            .enumerate()
            .map(|(i, (scratch, dir, key))| {
                if registered {
                    dir.write_json(
                        household::FILE,
                        &RegistryFile {
                            version: 2,
                            nodes: nodes.clone(),
                        },
                    )
                    .unwrap();
                }
                let desk = PeerDesk::new(dir, UUIDS[i], key, clock);
                Node {
                    _scratch: scratch,
                    desk,
                }
            })
            .collect()
    }

    /// Each node's HTTPS listener, node i at 127.0.0.(i + 1), one port.
    async fn listen(h: &[Node]) -> (u16, Vec<Scratch>) {
        listen_at(h, 0).await
    }

    async fn listen_at(h: &[Node], mut port: u16) -> (u16, Vec<Scratch>) {
        let mut kept = Vec::new();
        for (i, node) in h.iter().enumerate() {
            let ip = IpAddr::V4(Ipv4Addr::new(127, 0, 0, (i + 1) as u8));
            let listener = TcpListener::bind(SocketAddr::new(ip, port)).await.unwrap();
            port = listener.local_addr().unwrap().port();
            let scratch = Scratch::new();
            let booted = boot_only(&scratch);
            tokio::spawn(serve_tls_with_peers(
                listener,
                booted.identity.config.clone(),
                api_router(booted.app.clone()),
                node.desk.clone(),
                std::future::pending(),
            ));
            kept.push(scratch);
        }
        (port, kept)
    }

    /// The 127.0.0.1 sockets that reserve each group port drawn, kept until
    /// the binary exits: a port held only as a group port (224.0.0.251,
    /// shared) is free again for 127.0.0.1:0, and a test running beside
    /// could draw it and hear this one's packets.
    static RESERVED: Mutex<Vec<std::net::UdpSocket>> = Mutex::new(Vec::new());

    /// A free UDP port for the group, reserved for the run, and a listener
    /// on it.
    fn group_port() -> (u16, UdpSocket) {
        let probe = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
        let port = probe.local_addr().unwrap().port();
        RESERVED.lock().unwrap().push(probe);
        (port, open(&lo().unwrap()[0], port).unwrap())
    }

    #[tokio::test]
    async fn a_group_port_stays_taken_while_the_tests_run() {
        // The tests of this file run side by side, each on its own group
        // port. A port held only as a group port (224.0.0.251, shared) is
        // free again for 127.0.0.1:0, so another test could draw it and
        // hear this one's packets (record 2026-12-16-hostloop-withdraw-flake).
        let (port, _watcher) = group_port();
        assert!(
            std::net::UdpSocket::bind(("127.0.0.1", port)).is_err(),
            "group port {port} can be handed out again"
        );
    }

    fn timing(port: u16) -> Timing {
        Timing {
            port,
            probe_gap: Duration::from_millis(40),
            announce_gap: Duration::from_millis(80),
        }
    }

    struct Running {
        hosting: watch::Receiver<bool>,
        stop: watch::Sender<bool>,
        task: JoinHandle<()>,
    }

    fn start(
        desk: Arc<PeerDesk>,
        started: u64,
        peer_port: u16,
        own: fn() -> Option<Ipv4Addr>,
        group: u16,
    ) -> Running {
        start_with(
            desk,
            started,
            peer_port,
            own,
            timing(group),
            Duration::from_millis(50),
        )
    }

    fn start_with(
        desk: Arc<PeerDesk>,
        started: u64,
        peer_port: u16,
        own: fn() -> Option<Ipv4Addr>,
        timing: Timing,
        tick: Duration,
    ) -> Running {
        let (hosting_tx, hosting) = watch::channel(false);
        let (stop, mut stopped) = watch::channel(false);
        let setup = Setup {
            desk,
            started,
            peer_port,
            host_of: loopback,
            own,
            links: lo,
            timing,
            tick,
            beat_every: Duration::from_millis(100),
        };
        let task = tokio::spawn(host_loop::run(setup, hosting_tx, async move {
            let _ = stopped.wait_for(|s| *s).await;
        }));
        Running {
            hosting,
            stop,
            task,
        }
    }

    /// Stops the loop; whether it still said it hosts afterwards.
    async fn stop(r: Running) -> bool {
        r.stop.send(true).unwrap();
        timeout(Duration::from_secs(5), r.task)
            .await
            .unwrap()
            .unwrap();
        *r.hosting.borrow()
    }

    /// Whether the group hears a goodbye for `rikuri.local` at `addr` (a
    /// response whose record has TTL 0) within `within`.
    async fn goodbye(socket: &UdpSocket, addr: [u8; 4], within: Duration) -> bool {
        let deadline = Instant::now() + within;
        let mut buf = vec![0u8; 9000];
        while let Ok(Ok((n, _))) =
            timeout(deadline - Instant::now(), socket.recv_from(&mut buf)).await
        {
            let p = &buf[..n];
            if n > 16 && p[2] & 0x80 != 0 && p.ends_with(&addr) && p[n - 10..n - 6] == [0; 4] {
                return true;
            }
        }
        false
    }

    async fn becomes(r: &Running, value: bool, within: Duration) -> bool {
        let mut rx = r.hosting.clone();
        matches!(
            timeout(within, rx.wait_for(|v| *v == value)).await,
            Ok(Ok(_))
        )
    }

    /// Whether `check` holds within `within`, looked at every 20 ms. For a
    /// state that arrives over the network (a heartbeat over TLS): a fixed
    /// sleep before one look fails whenever the host is slower than the
    /// sleep, a deadline only when the state never comes.
    async fn eventually(within: Duration, check: impl Fn() -> bool) -> bool {
        let deadline = Instant::now() + within;
        loop {
            if check() {
                return true;
            }
            if Instant::now() >= deadline {
                return false;
            }
            sleep(Duration::from_millis(20)).await;
        }
    }

    /// Whether the group hears an announcement of `rikuri.local` at `addr`
    /// (a response whose record ends with the address) within `within`.
    async fn announced(socket: &UdpSocket, addr: [u8; 4], within: Duration) -> bool {
        let deadline = Instant::now() + within;
        let mut buf = vec![0u8; 9000];
        while let Ok(Ok((n, _))) =
            timeout(deadline - Instant::now(), socket.recv_from(&mut buf)).await
        {
            let p = &buf[..n];
            if n > 16 && p[2] & 0x80 != 0 && p.ends_with(&addr) && p[n - 10..n - 6] != [0; 4] {
                return true;
            }
        }
        false
    }

    /// What the node sent to the group within `within`, counted from the
    /// watcher's queue: its probes (queries whose record ends with `addr`)
    /// and its announcements of `rikuri.local` at `addr` (responses, TTL
    /// not 0). Anything else (the test's own claim, looped back) is not
    /// counted. The queue holds everything since the watcher opened, so a
    /// count is never split by when the test happened to be scheduled.
    async fn sent(socket: &UdpSocket, addr: [u8; 4], within: Duration) -> (usize, usize) {
        let deadline = Instant::now() + within;
        let mut buf = vec![0u8; 9000];
        let (mut probes, mut announcements) = (0, 0);
        while let Ok(Ok((n, _))) =
            timeout(deadline - Instant::now(), socket.recv_from(&mut buf)).await
        {
            let p = &buf[..n];
            if n <= 16 || !p.ends_with(&addr) {
                continue;
            }
            if p[2] & 0x80 == 0 {
                probes += 1;
            } else if p[n - 10..n - 6] != [0; 4] {
                announcements += 1;
            }
        }
        (probes, announcements)
    }

    /// Answers for `rikuri.local` at 10.0.0.9, as another device holding
    /// the name does.
    async fn claim_name(watcher: &UdpSocket, group: u16) {
        let mut claim = vec![0, 0, 0x84, 0, 0, 0, 0, 1, 0, 0, 0, 0];
        claim.extend_from_slice(b"\x06rikuri\x05local\x00");
        claim.extend_from_slice(&[0, 1, 0x80, 1, 0, 0, 0, 120, 0, 4, 10, 0, 0, 9]);
        let to = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(224, 0, 0, 251)), group);
        watcher.send_to(&claim, to).await.unwrap();
    }

    #[tokio::test]
    async fn the_earliest_joined_hosts_the_next_takes_over_and_none_takes_back() {
        let h = house(2, true, two);
        let (port, _s) = listen(&h).await;
        let (group, watcher) = group_port();
        // Both started 80 s ago: still inside the window, they listen.
        let a = start(h[0].desk.clone(), T - 80, port, first, group);
        let b = start(h[1].desk.clone(), T - 80, port, second, group);
        sleep(Duration::from_millis(500)).await;
        assert!(!*a.hosting.borrow() && !*b.hosting.borrow());
        // They hear each other.
        let within = Duration::from_secs(5);
        assert!(eventually(within, || h[0].desk.beats().contains_key(UUIDS[1])).await);
        assert!(eventually(within, || h[1].desk.beats().contains_key(UUIDS[0])).await);
        // The window passes: the earliest joined takes the name.
        TWO.store(T + 15, Ordering::SeqCst);
        assert!(becomes(&a, true, Duration::from_secs(3)).await);
        assert!(announced(&watcher, [127, 0, 0, 1], Duration::from_secs(3)).await);
        assert!(
            eventually(within, || {
                h[1].desk.beats().get(UUIDS[0]).is_some_and(|b| b.hosting)
            })
            .await
        );
        sleep(Duration::from_millis(500)).await;
        assert!(!*b.hosting.borrow());
        // The host stops, saying goodbye; once it has been silent for the
        // window, the next one takes the name.
        assert!(!stop(a).await, "still hosting after it stopped");
        assert!(goodbye(&watcher, [127, 0, 0, 1], Duration::from_secs(3)).await);
        sleep(Duration::from_millis(300)).await;
        assert!(!*b.hosting.borrow());
        TWO.store(T + 15 + SILENT_AFTER + 1, Ordering::SeqCst);
        assert!(becomes(&b, true, Duration::from_secs(3)).await);
        assert!(announced(&watcher, [127, 0, 0, 2], Duration::from_secs(3)).await);
        // The first comes back: it waits, hears the host, and never takes
        // the name back.
        let now = T + 15 + SILENT_AFTER + 1;
        let a = start(h[0].desk.clone(), now, port, first, group);
        sleep(Duration::from_millis(500)).await;
        for step in 1..=3 {
            TWO.store(now + step * 40, Ordering::SeqCst);
            sleep(Duration::from_millis(500)).await;
            assert!(!*a.hosting.borrow(), "took the name back at step {step}");
            assert!(*b.hosting.borrow());
        }
        stop(a).await;
        stop(b).await;
    }

    #[tokio::test]
    async fn two_hosts_that_hear_each_other_leave_the_name_to_the_earlier_joined() {
        // A network that was split: each node hosts on its own side (two
        // groups), and neither hears the other's beats (no listener yet).
        let h = house(2, true, healed);
        let reserved = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = reserved.local_addr().unwrap().port();
        drop(reserved);
        let (group_a, _wa) = group_port();
        let (group_b, watcher_b) = group_port();
        let a = start(h[0].desk.clone(), T - SILENT_AFTER, port, first, group_a);
        let b = start(h[1].desk.clone(), T - SILENT_AFTER, port, second, group_b);
        assert!(becomes(&a, true, Duration::from_secs(3)).await);
        assert!(becomes(&b, true, Duration::from_secs(3)).await);
        // B has announced the name on its side (a node stopped while still
        // probing sends no goodbye, rightly).
        assert!(announced(&watcher_b, [127, 0, 0, 2], Duration::from_secs(3)).await);
        // The split heals: the beats get through, and the later joined
        // yields, saying goodbye on its side.
        let (_, _s) = listen_at(&h, port).await;
        assert!(becomes(&b, false, Duration::from_secs(3)).await);
        assert!(goodbye(&watcher_b, [127, 0, 0, 2], Duration::from_secs(3)).await);
        sleep(Duration::from_millis(300)).await;
        assert!(*a.hosting.borrow());
        assert!(!*b.hosting.borrow());
        stop(a).await;
        stop(b).await;
    }

    #[tokio::test]
    async fn a_household_of_one_hosts_at_once() {
        let h = house(1, false, alone);
        let (group, watcher) = group_port();
        let a = start(h[0].desk.clone(), T, 1, first, group);
        assert!(becomes(&a, true, Duration::from_secs(3)).await);
        assert!(announced(&watcher, [127, 0, 0, 1], Duration::from_secs(3)).await);
        stop(a).await;
    }

    #[tokio::test]
    async fn without_an_address_on_the_lan_it_does_not_answer() {
        let h = house(1, false, nowhere);
        let (group, watcher) = group_port();
        let a = start(h[0].desk.clone(), T, 1, no_address, group);
        assert!(!becomes(&a, true, Duration::from_millis(600)).await);
        assert!(!announced(&watcher, [127, 0, 0, 1], Duration::from_millis(300)).await);
        stop(a).await;
    }

    #[tokio::test]
    async fn another_device_holding_the_name_makes_it_withdraw_for_a_window() {
        let h = house(1, false, claimed);
        let (group, watcher) = group_port();
        let a = start(h[0].desk.clone(), T, 1, first, group);
        // Answer its first probe with a claim of the name for 10.0.0.9.
        let mut buf = vec![0u8; 9000];
        let (n, _) = timeout(Duration::from_secs(3), watcher.recv_from(&mut buf))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(buf[2] & 0x80, 0, "the first packet is a probe");
        let _ = n;
        claim_name(&watcher, group).await;
        // It withdraws, and does not try again within the window. A run
        // that has started may still finish probing and announce before
        // it reads the claim (its timers all come due when the runtime was
        // held up); that is this run, not a new try. A new try starts with
        // probes of its own, so over the whole window the group hears at
        // most one run's worth (the root cause of the flake at the old
        // line 397, owner 2026-12-16; record 2026-12-16-hostloop-withdraw-flake).
        let (probes, announcements) = sent(&watcher, OURS, Duration::from_millis(600)).await;
        assert!(!*a.hosting.borrow());
        CLAIMED.store(T + SILENT_AFTER - 1, Ordering::SeqCst);
        let (later_probes, later) = sent(&watcher, OURS, Duration::from_millis(400)).await;
        assert!(!*a.hosting.borrow());
        let probes = 1 + probes + later_probes;
        let announcements = announcements + later;
        assert!(probes <= PROBES, "{probes} probes: it tried again");
        assert!(
            announcements <= ANNOUNCEMENTS,
            "{announcements} announcements"
        );
        // After it, it tries again.
        CLAIMED.store(T + SILENT_AFTER, Ordering::SeqCst);
        assert!(becomes(&a, true, Duration::from_secs(3)).await);
        stop(a).await;
    }

    #[tokio::test]
    async fn a_claim_heard_after_its_announcement_makes_it_withdraw_for_a_window() {
        // The other device's claim lands after this node announced: what a
        // held-up scheduler can make of the test above (its old line 397
        // failed once under load; owner 2026-12-16), here every time.
        let h = house(1, false, late);
        let (group, watcher) = group_port();
        let a = start(h[0].desk.clone(), T, 1, first, group);
        assert!(becomes(&a, true, Duration::from_secs(3)).await);
        claim_name(&watcher, group).await;
        // It withdraws, and does not try again within the window: the
        // group hears the one run that announced, and nothing more.
        let (probes, announcements) = sent(&watcher, OURS, Duration::from_millis(600)).await;
        assert!(!*a.hosting.borrow());
        LATE.store(T + SILENT_AFTER - 1, Ordering::SeqCst);
        let (later_probes, later) = sent(&watcher, OURS, Duration::from_millis(400)).await;
        assert!(!*a.hosting.borrow());
        assert_eq!(probes + later_probes, PROBES, "it tried again");
        let announcements = announcements + later;
        assert!(
            (1..=ANNOUNCEMENTS).contains(&announcements),
            "{announcements} announcements"
        );
        // After it, it tries again.
        LATE.store(T + SILENT_AFTER, Ordering::SeqCst);
        assert!(becomes(&a, true, Duration::from_secs(3)).await);
        stop(a).await;
    }

    /// What `rikuri.local` gets at the node now, through its real HTTPS
    /// entry point: the status of a page asked by that name, and whether
    /// the household page, asked by the signed-in owner, says it hosts.
    async fn door(node: &Daemon, session: &str) -> (u16, bool) {
        let page = ok(node, Req::get("/api/setup").header("Host", "rikuri.local")).await;
        let household = ok(node, Req::get("/api/household").cookie(session)).await;
        assert_eq!(household.status, 200, "{}", household.body);
        (page.status, household.json()["hosting"].as_bool().unwrap())
    }

    const SHUT: bool = false;
    const OPEN: bool = true;

    #[tokio::test]
    async fn the_front_door_opens_only_once_the_name_is_announced_and_shuts_at_once_on_a_conflict()
    {
        // Owner 2026-12-13 (verifier r1 I1 of #223): no page by the name and
        // the node not hosting while the name is still being probed, and none from the
        // moment another device claims it, not one tick later. The tick is
        // 10 s here, so only the responder itself can open or shut in time.
        let node = Daemon::start().await;
        let reply = claim(&node, PASSWORD).await;
        assert_eq!(reply.status, 201, "{}", reply.body);
        let session = reply.session_cookie();
        let dir = StateDir::open(&node.scratch.0).unwrap();
        let raw = std::fs::read(node.scratch.0.join(node_id::FILE)).unwrap();
        let id: serde_json::Value = serde_json::from_slice(&raw).unwrap();
        let key = node_key::ensure(&dir).unwrap().0;
        let desk = PeerDesk::new(dir, id["uuid"].as_str().unwrap(), key, gated);
        assert!(node.booted.app.serve_household(Arc::clone(&desk)));
        let (group, watcher) = group_port();
        let slow = Timing {
            port: group,
            probe_gap: Duration::from_millis(300),
            announce_gap: Duration::from_millis(300),
        };
        let a = start_with(desk, T, 1, first, slow, Duration::from_secs(10));
        assert!(node.booted.app.open_front_door(a.hosting.clone()));
        // Each of the three probes: the name is not this node's yet.
        let mut buf = vec![0u8; 9000];
        for probe in 1..=3 {
            let (n, _) = timeout(Duration::from_secs(3), watcher.recv_from(&mut buf))
                .await
                .unwrap()
                .unwrap();
            assert!(n > 2 && buf[2] & 0x80 == 0, "packet {probe} is a probe");
            assert!(!*a.hosting.borrow(), "open at probe {probe}");
            assert_eq!(door(&node, &session).await, (421, SHUT), "probe {probe}");
        }
        // Announced: open.
        assert!(announced(&watcher, [127, 0, 0, 1], Duration::from_secs(3)).await);
        assert!(becomes(&a, true, Duration::from_millis(500)).await);
        assert_eq!(door(&node, &session).await, (200, OPEN));
        // Another device claims the name: shut at once.
        let mut theirs = vec![0, 0, 0x84, 0, 0, 0, 0, 1, 0, 0, 0, 0];
        theirs.extend_from_slice(b"\x06rikuri\x05local\x00");
        theirs.extend_from_slice(&[0, 1, 0x80, 1, 0, 0, 0, 120, 0, 4, 10, 0, 0, 9]);
        let to = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(224, 0, 0, 251)), group);
        watcher.send_to(&theirs, to).await.unwrap();
        assert!(
            becomes(&a, false, Duration::from_secs(1)).await,
            "still open a second after the conflict"
        );
        assert_eq!(door(&node, &session).await, (421, SHUT));
        stop(a).await;
    }
}
