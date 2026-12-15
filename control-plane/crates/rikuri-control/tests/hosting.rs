//! Who hosts `rikuri.local`, in the daemon: a round of heartbeats to every
//! current peer through their real HTTPS listeners on loopback (each node
//! at its own 127.0.0.x, one port), and the decision read from what was
//! heard, each refusal included.
//! Record: docs/build-records/2026-12-13-household-t4b-election.md

mod common;

#[cfg(test)]
mod tests {
    use std::net::{IpAddr, Ipv4Addr, SocketAddr};
    use std::sync::Arc;

    use base64ct::{Base64, Encoding};
    use rikuri_control::election::{Beat, Choice, SILENT_AFTER};
    use rikuri_control::hosting::{self, beat_round, decide};
    use rikuri_control::household::{self, Member, RegistryFile};
    use rikuri_control::node_key::{self, NodeKey};
    use rikuri_control::peer_link::{PeerDesk, PeerError};
    use rikuri_control::state::StateDir;
    use rikuri_control::{api_router, serve_tls_with_peers};
    use tokio::net::TcpListener;

    use super::common::{Scratch, boot_only};

    const UUIDS: [&str; 4] = [
        "11111111-1111-4111-8111-111111111111",
        "22222222-2222-4222-8222-222222222222",
        "33333333-3333-4333-8333-333333333333",
        "44444444-4444-4444-8444-444444444444",
    ];
    const T: u64 = 2_000_000_000;

    fn at_t() -> Option<u64> {
        Some(T)
    }

    fn no_clock() -> Option<u64> {
        None
    }

    /// Node i (join number i + 1) is at 127.0.0.(i + 1); join number 3 is
    /// a name that is found nowhere.
    fn loopback(member: &Member) -> String {
        if member.joined == 3 {
            "nonexistent.invalid".to_owned()
        } else {
            format!("127.0.0.{}", member.joined)
        }
    }

    struct Node {
        _scratch: Scratch,
        dir: StateDir,
        desk: Arc<PeerDesk>,
    }

    fn house_with(flags: [(bool, bool); 4], clock: fn() -> Option<u64>) -> Vec<Node> {
        let made: Vec<(Scratch, StateDir, NodeKey)> = (0..4)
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
                removed: flags[i].0,
                pending: flags[i].1,
            })
            .collect();
        made.into_iter()
            .enumerate()
            .map(|(i, (scratch, dir, key))| {
                dir.write_json(
                    household::FILE,
                    &RegistryFile {
                        version: 2,
                        nodes: nodes.clone(),
                    },
                )
                .unwrap();
                let desk = PeerDesk::new(dir.clone(), UUIDS[i], key, clock);
                Node {
                    _scratch: scratch,
                    dir,
                    desk,
                }
            })
            .collect()
    }

    /// Listens for `nodes` (indexes, each at 127.0.0.(i + 1)) on one port.
    async fn listen(h: &[Node], nodes: &[usize]) -> (u16, Vec<Scratch>) {
        let mut port = 0;
        let mut kept = Vec::new();
        for &i in nodes {
            let ip = IpAddr::V4(Ipv4Addr::new(127, 0, 0, (i + 1) as u8));
            let listener = TcpListener::bind(SocketAddr::new(ip, port)).await.unwrap();
            port = listener.local_addr().unwrap().port();
            let scratch = Scratch::new();
            let booted = boot_only(&scratch);
            tokio::spawn(serve_tls_with_peers(
                listener,
                booted.identity.config.clone(),
                api_router(booted.app.clone()),
                h[i].desk.clone(),
                std::future::pending(),
            ));
            kept.push(scratch);
        }
        (port, kept)
    }

    fn uuids(round: &hosting::Round) -> Vec<&str> {
        round.iter().map(|(u, _)| u.as_str()).collect()
    }

    #[test]
    fn a_node_without_an_owner_hosts_nothing_until_its_id_is_made() {
        let scratch = Scratch::new();
        std::fs::create_dir_all(&scratch.0).unwrap();
        let dir = StateDir::open(&scratch.0).unwrap();
        let key = node_key::ensure(&dir).unwrap().0;
        let desk = PeerDesk::for_node(dir.clone(), key, at_t);
        // Unclaimed and not joined: no ID, no household of one, no name.
        assert!(matches!(desk.me(), Err(PeerError::NoNodeId)));
        assert!(matches!(decide(&desk, 0, false), Err(PeerError::NoNodeId)));
        assert!(matches!(desk.registry(), Err(PeerError::NoNodeId)));
        // The claim (or the join) makes it: from then on the same desk
        // knows it, without a restart, and a node alone hosts (P10).
        let made = rikuri_control::node_id::ensure(&dir, T).unwrap();
        assert_eq!(desk.me().unwrap(), made);
        assert_eq!(decide(&desk, 0, false).unwrap(), Choice::Host);
        // Kept once read: a file lost afterwards changes nothing.
        std::fs::remove_file(scratch.0.join(rikuri_control::node_id::FILE)).unwrap();
        assert_eq!(desk.me().unwrap(), made);
        // An ID file that cannot be read is said, not taken as none.
        let scratch = Scratch::new();
        std::fs::create_dir_all(&scratch.0).unwrap();
        let dir = StateDir::open(&scratch.0).unwrap();
        std::fs::write(scratch.0.join(rikuri_control::node_id::FILE), b"{broken").unwrap();
        let key = node_key::ensure(&dir).unwrap().0;
        let desk = PeerDesk::for_node(dir, key, at_t);
        assert!(
            matches!(desk.me(), Err(PeerError::NodeId(_))),
            "{:?}",
            desk.me()
        );
    }

    #[test]
    fn a_peer_is_found_at_its_local_name() {
        let m = Member {
            uuid: UUIDS[0].to_owned(),
            name: "node7".to_owned(),
            key: String::new(),
            joined: 7,
            removed: false,
            pending: false,
        };
        assert_eq!(hosting::local_name(&m), "node7.local");
    }

    #[tokio::test]
    async fn a_round_beats_every_current_peer_and_no_one_else() {
        // 0 sends; 1 current, 2 removed, 3 pending.
        let h = house_with(
            [(false, false), (false, false), (true, false), (false, true)],
            at_t,
        );
        // Node 2 is "nonexistent.invalid"; it is removed, so never asked.
        let (port, _s) = listen(&h, &[1, 3]).await;
        let round = beat_round(h[0].desk.clone(), true, loopback, port)
            .await
            .unwrap();
        assert_eq!(uuids(&round), vec![UUIDS[1]]);
        assert!(round[0].1.is_ok(), "{:?}", round[0].1);
        assert_eq!(
            h[1].desk.beats().get(UUIDS[0]),
            Some(&Beat {
                at: T,
                hosting: true
            })
        );
        assert!(h[3].desk.beats().is_empty());
        // Saying it no longer hosts.
        let round = beat_round(h[0].desk.clone(), false, loopback, port)
            .await
            .unwrap();
        assert!(round[0].1.is_ok());
        assert!(!h[1].desk.beats()[UUIDS[0]].hosting);
    }

    #[tokio::test]
    async fn a_peer_not_found_or_not_answering_is_an_error_on_its_own_line() {
        let h = house_with([(false, false); 4], at_t);
        // 1 listens; 2 is found nowhere; 3 is at an address nobody serves.
        let (port, _s) = listen(&h, &[1]).await;
        let round = beat_round(h[0].desk.clone(), false, loopback, port)
            .await
            .unwrap();
        assert_eq!(uuids(&round), vec![UUIDS[1], UUIDS[2], UUIDS[3]]);
        assert!(round[0].1.is_ok(), "{:?}", round[0].1);
        assert!(
            matches!(round[1].1, Err(PeerError::Unresolved)),
            "{:?}",
            round[1].1
        );
        assert!(
            matches!(round[2].1, Err(PeerError::Io(_))),
            "{:?}",
            round[2].1
        );
        assert_eq!(h[1].desk.beats().len(), 1);
    }

    #[tokio::test]
    async fn a_refusal_there_is_an_error_on_its_line() {
        let h = house_with([(false, false); 4], at_t);
        // Node 1's listener cannot read its clock: it refuses every beat.
        let refusing = {
            let dir = h[1].dir.clone();
            let key = node_key::load(&dir).unwrap().unwrap();
            PeerDesk::new(dir, UUIDS[1], key, no_clock)
        };
        let ip = IpAddr::V4(Ipv4Addr::new(127, 0, 0, 2));
        let listener = TcpListener::bind(SocketAddr::new(ip, 0)).await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let scratch = Scratch::new();
        let booted = boot_only(&scratch);
        tokio::spawn(serve_tls_with_peers(
            listener,
            booted.identity.config.clone(),
            api_router(booted.app.clone()),
            refusing.clone(),
            std::future::pending(),
        ));
        let round = beat_round(h[0].desk.clone(), true, loopback, port)
            .await
            .unwrap();
        assert!(
            matches!(round[0].1, Err(PeerError::RefusedThere)),
            "{:?}",
            round[0].1
        );
        assert!(refusing.beats().is_empty());
    }

    #[tokio::test]
    async fn no_household_no_round() {
        let scratch = Scratch::new();
        std::fs::create_dir_all(&scratch.0).unwrap();
        let dir = StateDir::open(&scratch.0).unwrap();
        let key = node_key::ensure(&dir).unwrap().0;
        let desk = PeerDesk::new(dir, UUIDS[0], key, at_t);
        assert!(matches!(
            beat_round(desk.clone(), true, loopback, 1).await,
            Err(PeerError::NoHousehold)
        ));
        // A household of one hosts (P10).
        assert_eq!(decide(&desk, T, false).unwrap(), Choice::Host);
    }

    #[tokio::test]
    async fn the_decision_reads_the_registry_and_the_beats() {
        let h = house_with([(false, false); 4], at_t);
        let long_ago = T - SILENT_AFTER;
        // Just started among other nodes, nobody heard: wait.
        assert_eq!(decide(&h[0].desk, T, false).unwrap(), Choice::Wait);
        // After the window, the lowest join number running takes it: having
        // heard nobody, each node counts only itself as running.
        assert_eq!(decide(&h[0].desk, long_ago, false).unwrap(), Choice::Host);
        assert_eq!(decide(&h[1].desk, long_ago, false).unwrap(), Choice::Host);
        // Node 1 hears node 0 host: it yields, and keeps yielding.
        let (port, _s) = listen(&h, &[1]).await;
        beat_round(h[0].desk.clone(), true, loopback, port)
            .await
            .unwrap();
        assert_eq!(decide(&h[1].desk, T, false).unwrap(), Choice::Yield);
        // Node 1 hosting while node 0 says it hosts: the lower join number
        // keeps it, node 1 yields.
        assert_eq!(decide(&h[1].desk, long_ago, true).unwrap(), Choice::Yield);
        // Node 1 hosting while node 0 runs and does not host: node 1 keeps
        // the name (no take-back), though node 0 joined earlier (mutant H08).
        beat_round(h[0].desk.clone(), false, loopback, port)
            .await
            .unwrap();
        assert_eq!(decide(&h[1].desk, long_ago, true).unwrap(), Choice::Host);
        assert_eq!(decide(&h[1].desk, long_ago, false).unwrap(), Choice::Yield);
    }

    #[tokio::test]
    async fn an_unreadable_clock_or_registry_decides_nothing() {
        let h = house_with([(false, false); 4], no_clock);
        assert!(matches!(
            decide(&h[0].desk, T - SILENT_AFTER, false),
            Err(PeerError::Clock)
        ));
        assert!(matches!(
            beat_round(h[0].desk.clone(), true, loopback, 1).await,
            Err(PeerError::Clock)
        ));
        let g = house_with([(false, false); 4], at_t);
        g[0].dir.write(household::FILE, b"{ not json").unwrap();
        assert!(matches!(
            decide(&g[0].desk, T - SILENT_AFTER, false),
            Err(PeerError::Household(_))
        ));
        assert!(matches!(
            beat_round(g[0].desk.clone(), true, loopback, 1).await,
            Err(PeerError::Household(_))
        ));
    }
}
