// The rikuri.local responder on real sockets (household HTTPS plan P8, D30
// option B): the allow-list of links, then whole runs on loopback, each test
// on its own port, a listener joined to the group beside it, as resolved is
// on a node. Every packet the responder sends is compared with mdns.rs's own
// encoders, pinned as bytes in tests/mdns.rs; every packet sent to it is
// built here byte by byte.
// Record: docs/build-records/2026-12-13-household-t4b-election.md

#[cfg(test)]
mod tests {
    use std::fs;
    use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4};
    use std::path::Path;
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use rikuri_control::mdns::{self, GROUP, TTL};
    use rikuri_control::responder::{
        ANNOUNCEMENTS, Ended, Link, Owned, PROBES, Timing, allowed_links, open, run,
    };
    use tokio::net::UdpSocket;
    use tokio::sync::watch;
    use tokio::task::JoinHandle;
    use tokio::time::{Instant, timeout};

    const OWN: Ipv4Addr = Ipv4Addr::new(192, 0, 2, 7);

    fn lo() -> Link {
        Link {
            name: "lo".to_owned(),
            index: 1,
        }
    }

    fn timing(port: u16) -> Timing {
        Timing {
            port,
            probe_gap: Duration::from_millis(60),
            announce_gap: Duration::from_millis(120),
        }
    }

    /// A listener on the group, the way resolved shares the port.
    fn listener(port: u16) -> UdpSocket {
        open(&lo(), port).unwrap()
    }

    async fn recv(socket: &UdpSocket, wait: Duration) -> Option<(Vec<u8>, SocketAddr)> {
        let mut buf = vec![0u8; 9000];
        match timeout(wait, socket.recv_from(&mut buf)).await {
            Ok(Ok((n, from))) => Some((buf[..n].to_vec(), from)),
            _ => None,
        }
    }

    /// Every packet heard until `wait` passes with nothing new, with the time
    /// since `since`.
    async fn drain(socket: &UdpSocket, wait: Duration, since: Instant) -> Vec<(Vec<u8>, Duration)> {
        let mut out = Vec::new();
        while let Some((p, _)) = recv(socket, wait).await {
            out.push((p, since.elapsed()));
        }
        out
    }

    struct Running {
        stop: watch::Sender<bool>,
        task: JoinHandle<std::io::Result<Ended>>,
    }

    fn start(port: u16, t: Timing) -> Running {
        let socket = open(&lo(), port).unwrap();
        let (stop, mut stopped) = watch::channel(false);
        let task = tokio::spawn(async move {
            let owned: Owned = Arc::new(|_| {});
            run(&socket, OWN, t, &mut stopped, &owned).await
        });
        Running { stop, task }
    }

    async fn ended(r: Running) -> Ended {
        timeout(Duration::from_secs(5), r.task)
            .await
            .unwrap()
            .unwrap()
            .unwrap()
    }

    /// A query for rikuri.local, type A, class IN, built by hand.
    fn query(id: u16) -> Vec<u8> {
        let mut p = vec![(id >> 8) as u8, id as u8, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0];
        p.extend_from_slice(b"\x06rikuri\x05local\x00");
        p.extend_from_slice(&[0, 1, 0, 1]);
        p
    }

    /// A response claiming rikuri.local for `addr` with `ttl`, by hand.
    fn claim(addr: [u8; 4], ttl: u32) -> Vec<u8> {
        let mut p = vec![0, 0, 0x84, 0, 0, 0, 0, 1, 0, 0, 0, 0];
        p.extend_from_slice(b"\x06rikuri\x05local\x00");
        p.extend_from_slice(&[0, 1, 0x80, 1]);
        p.extend_from_slice(&ttl.to_be_bytes());
        p.extend_from_slice(&[0, 4]);
        p.extend_from_slice(&addr);
        p
    }

    /// Another prober's probe for `addr`, by hand.
    fn rival_probe(addr: [u8; 4]) -> Vec<u8> {
        let mut p = vec![0, 0, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0];
        p.extend_from_slice(b"\x06rikuri\x05local\x00");
        p.extend_from_slice(&[0, 255, 0x80, 1]);
        p.extend_from_slice(&[0xC0, 12, 0, 1, 0, 1, 0, 0, 0, 120, 0, 4]);
        p.extend_from_slice(&addr);
        p
    }

    fn group(port: u16) -> SocketAddrV4 {
        SocketAddrV4::new(GROUP, port)
    }

    // ---- the allow-list -------------------------------------------------

    fn link_dir(root: &Path, name: &str, index: &str, device: bool) {
        let d = root.join(name);
        fs::create_dir_all(&d).unwrap();
        fs::write(d.join("ifindex"), index).unwrap();
        if device {
            fs::create_dir_all(d.join("device")).unwrap();
        }
    }

    fn scratch(name: &str) -> std::path::PathBuf {
        let d =
            std::env::temp_dir().join(format!("rikuri-responder-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn only_links_with_hardware_are_allowed_and_never_loopback() {
        let root = scratch("links");
        // Created out of order both ways: a directory may list its entries
        // in creation order or in reverse (tmpfs).
        link_dir(&root, "wlan0", "3\n", true);
        link_dir(&root, "eth1", "4\n", true);
        link_dir(&root, "eth0", "2\n", true);
        link_dir(&root, "veth1a2b", "7\n", false);
        link_dir(&root, "podman0", "5\n", false);
        link_dir(&root, "lo", "1\n", true);
        assert_eq!(
            allowed_links(&root).unwrap(),
            vec![
                Link {
                    name: "eth0".to_owned(),
                    index: 2
                },
                Link {
                    name: "eth1".to_owned(),
                    index: 4
                },
                Link {
                    name: "wlan0".to_owned(),
                    index: 3
                },
            ]
        );
    }

    #[test]
    fn an_unreadable_index_is_an_error_not_a_skipped_link() {
        let root = scratch("badindex");
        link_dir(&root, "eth0", "2\n", true);
        link_dir(&root, "eth1", "two\n", true);
        assert!(allowed_links(&root).is_err());
        let root = scratch("noindex");
        fs::create_dir_all(root.join("eth0").join("device")).unwrap();
        assert!(allowed_links(&root).is_err());
    }

    #[test]
    fn no_allowed_link_is_refused() {
        let root = scratch("none");
        link_dir(&root, "veth0", "4\n", false);
        assert!(allowed_links(&root).is_err());
        assert!(allowed_links(&root.join("missing")).is_err());
    }

    // ---- the socket -----------------------------------------------------

    #[tokio::test]
    async fn the_socket_shares_the_port_and_hears_the_group_on_its_link() {
        let a = open(&lo(), 35360).unwrap();
        let b = open(&lo(), 35360).unwrap();
        a.send_to(b"ping", group(35360)).await.unwrap();
        let (p, _) = recv(&b, Duration::from_secs(2)).await.unwrap();
        assert_eq!(p, b"ping");
    }

    #[test]
    fn a_link_that_does_not_exist_is_refused() {
        let bad = Link {
            name: "nolink9".to_owned(),
            index: 999_999,
        };
        assert!(open(&bad, 35361).is_err());
    }

    // ---- whole runs -----------------------------------------------------

    #[tokio::test]
    async fn three_probes_then_two_announcements_then_answers_then_a_goodbye() {
        let port = 35362;
        let t = timing(port);
        let ear = listener(port);
        let since = Instant::now();
        let r = start(port, t);
        let heard = drain(&ear, Duration::from_millis(500), since).await;
        let packets: Vec<&Vec<u8>> = heard.iter().map(|(p, _)| p).collect();
        let probe = mdns::probe(OWN);
        let announce = mdns::announce(OWN, TTL);
        let mut expected = vec![&probe; PROBES];
        expected.extend(vec![&announce; ANNOUNCEMENTS]);
        assert_eq!(packets, expected);
        // The pauses: probes a probe gap apart, the first announcement a
        // probe gap after the last probe, the second an announce gap later.
        for w in heard.windows(2).take(PROBES) {
            assert!(w[1].1 - w[0].1 >= t.probe_gap - Duration::from_millis(5));
        }
        let last = &heard[PROBES + ANNOUNCEMENTS - 2..];
        assert!(last[1].1 - last[0].1 >= t.announce_gap - Duration::from_millis(5));
        // A query from the group's port: answered to the group.
        ear.send_to(&query(0), group(port)).await.unwrap();
        let (sent, _) = recv(&ear, Duration::from_secs(1)).await.unwrap();
        assert_eq!(sent, query(0), "our own query, looped back");
        let (answer, _) = recv(&ear, Duration::from_secs(1)).await.unwrap();
        assert_eq!(answer, announce);
        // Stopped: one goodbye.
        r.stop.send(true).unwrap();
        let tail = drain(&ear, Duration::from_millis(300), since).await;
        assert_eq!(ended(r).await, Ended::Stopped);
        let tail: Vec<Vec<u8>> = tail.into_iter().map(|(p, _)| p).collect();
        assert_eq!(tail, vec![mdns::announce(OWN, 0)]);
    }

    /// What the run said about the name, each time with the packets the
    /// group had heard since the last time.
    type Said = Arc<Mutex<Vec<(bool, Vec<Vec<u8>>)>>>;

    #[tokio::test]
    async fn the_run_owns_the_name_after_its_probes_and_gives_it_up_before_its_goodbye() {
        // Verifier r1 I1 of #223: the front door follows what the run says.
        let port = 35380;
        let ear = Arc::new(listener(port));
        let said: Said = Arc::new(Mutex::new(Vec::new()));
        let owned: Owned = {
            let (ear, said) = (Arc::clone(&ear), Arc::clone(&said));
            Arc::new(move |yes| {
                let mut heard = Vec::new();
                let mut buf = vec![0u8; 9000];
                while let Ok((n, _)) = ear.try_recv_from(&mut buf) {
                    heard.push(buf[..n].to_vec());
                }
                said.lock().unwrap().push((yes, heard));
            })
        };
        let socket = open(&lo(), port).unwrap();
        let (stop, mut stopped) = watch::channel(false);
        let t = timing(port);
        let task = tokio::spawn(async move { run(&socket, OWN, t, &mut stopped, &owned).await });
        tokio::time::sleep(Duration::from_millis(700)).await;
        stop.send(true).unwrap();
        let done = timeout(Duration::from_secs(5), task)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(done.unwrap(), Ended::Stopped);
        let said = said.lock().unwrap().clone();
        let goodbye = mdns::announce(OWN, 0);
        assert_eq!(said.len(), 3, "{said:?}");
        // Owned only once all three probes went out.
        assert!(said[0].0);
        let probes = said[0].1.iter().filter(|p| **p == mdns::probe(OWN)).count();
        assert_eq!(probes, PROBES);
        // Given up at the stop, before the goodbye was sent; and again when
        // the run returns.
        assert!(!said[1].0);
        assert!(!said[1].1.contains(&goodbye), "the goodbye went out first");
        assert!(!said[2].0);
    }

    #[tokio::test]
    async fn a_legacy_query_is_answered_to_its_own_port_only() {
        let port = 35363;
        let ear = listener(port);
        let r = start(port, timing(port));
        drain(&ear, Duration::from_millis(500), Instant::now()).await;
        let asker = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        asker.send_to(&query(0x1234), group(port)).await.unwrap();
        let (answer, _) = recv(&asker, Duration::from_secs(1)).await.unwrap();
        let parsed = mdns::parse(&answer).unwrap();
        assert_eq!(parsed.id, 0x1234);
        assert_eq!(parsed.answers.len(), 1);
        assert_eq!(parsed.answers[0].ttl, mdns::LEGACY_TTL);
        assert_eq!(parsed.answers[0].data, OWN.octets());
        // The group heard the question, not the answer.
        let heard = drain(&ear, Duration::from_millis(200), Instant::now()).await;
        let heard: Vec<Vec<u8>> = heard.into_iter().map(|(p, _)| p).collect();
        assert_eq!(heard, vec![query(0x1234)]);
        r.stop.send(true).unwrap();
        assert_eq!(ended(r).await, Ended::Stopped);
    }

    #[tokio::test]
    async fn noise_is_ignored_and_the_responder_keeps_answering() {
        let port = 35364;
        let ear = listener(port);
        let r = start(port, timing(port));
        drain(&ear, Duration::from_millis(500), Instant::now()).await;
        for junk in [
            &b""[..],
            &[0xFF; 3][..],
            &[0u8; 9001][..],
            &[0, 0, 0, 0, 0, 9][..],
        ] {
            ear.send_to(junk, group(port)).await.unwrap();
        }
        ear.send_to(&query(0), group(port)).await.unwrap();
        let heard = drain(&ear, Duration::from_millis(300), Instant::now()).await;
        assert_eq!(heard.last().unwrap().0, mdns::announce(OWN, TTL));
        assert!(!r.task.is_finished());
        r.stop.send(true).unwrap();
        assert_eq!(ended(r).await, Ended::Stopped);
    }

    #[tokio::test]
    async fn an_oversized_claim_is_refused_unread_not_cut_and_obeyed() {
        let port = 35371;
        let ear = listener(port);
        let r = start(port, timing(port));
        drain(&ear, Duration::from_millis(500), Instant::now()).await;
        let mut big = claim([192, 0, 2, 9], TTL);
        big.resize(mdns::MAX_PACKET + 1, 0);
        ear.send_to(&big, group(port)).await.unwrap();
        ear.send_to(&query(0), group(port)).await.unwrap();
        let heard = drain(&ear, Duration::from_millis(300), Instant::now()).await;
        assert_eq!(heard.last().unwrap().0, mdns::announce(OWN, TTL));
        assert!(!r.task.is_finished());
        r.stop.send(true).unwrap();
        assert_eq!(ended(r).await, Ended::Stopped);
    }

    #[tokio::test]
    async fn unicast_to_the_port_is_never_taken_from_resolved() {
        let port = 35372;
        let ear = listener(port);
        let r = start(port, timing(port));
        drain(&ear, Duration::from_millis(500), Instant::now()).await;
        let asker = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        asker
            .send_to(&query(0x4321), (Ipv4Addr::LOCALHOST, port))
            .await
            .unwrap();
        assert_eq!(recv(&asker, Duration::from_millis(400)).await, None);
        r.stop.send(true).unwrap();
        assert_eq!(ended(r).await, Ended::Stopped);
    }

    #[tokio::test]
    async fn a_rival_holder_once_published_withdraws_without_a_goodbye() {
        let port = 35365;
        let ear = listener(port);
        let r = start(port, timing(port));
        drain(&ear, Duration::from_millis(500), Instant::now()).await;
        ear.send_to(&claim([192, 0, 2, 9], TTL), group(port))
            .await
            .unwrap();
        assert_eq!(ended(r).await, Ended::Conflict);
        let heard = drain(&ear, Duration::from_millis(300), Instant::now()).await;
        let heard: Vec<Vec<u8>> = heard.into_iter().map(|(p, _)| p).collect();
        assert_eq!(heard, vec![claim([192, 0, 2, 9], TTL)]);
    }

    #[tokio::test]
    async fn a_rival_holder_while_probing_ends_it_before_any_announcement() {
        let port = 35366;
        let ear = listener(port);
        let t = Timing {
            port,
            probe_gap: Duration::from_millis(200),
            announce_gap: Duration::from_millis(200),
        };
        let r = start(port, t);
        // The first probe arrives within one gap; answer it at once.
        let (first, _) = recv(&ear, Duration::from_secs(1)).await.unwrap();
        assert_eq!(first, mdns::probe(OWN));
        ear.send_to(&claim([192, 0, 2, 9], TTL), group(port))
            .await
            .unwrap();
        assert_eq!(ended(r).await, Ended::Conflict);
        let heard = drain(&ear, Duration::from_millis(500), Instant::now()).await;
        assert!(heard.iter().all(|(p, _)| *p != mdns::announce(OWN, TTL)));
    }

    #[tokio::test]
    async fn a_rival_prober_that_sorts_later_wins_the_tie() {
        let port = 35367;
        let ear = listener(port);
        let t = Timing {
            port,
            probe_gap: Duration::from_millis(200),
            announce_gap: Duration::from_millis(200),
        };
        let r = start(port, t);
        recv(&ear, Duration::from_secs(1)).await.unwrap();
        ear.send_to(&rival_probe([192, 0, 2, 200]), group(port))
            .await
            .unwrap();
        assert_eq!(ended(r).await, Ended::LostTie);
    }

    #[tokio::test]
    async fn a_rival_prober_that_sorts_earlier_loses_and_we_publish() {
        let port = 35368;
        let ear = listener(port);
        let t = Timing {
            port,
            probe_gap: Duration::from_millis(200),
            announce_gap: Duration::from_millis(200),
        };
        let r = start(port, t);
        recv(&ear, Duration::from_secs(1)).await.unwrap();
        ear.send_to(&rival_probe([192, 0, 2, 1]), group(port))
            .await
            .unwrap();
        let heard = drain(&ear, Duration::from_millis(600), Instant::now()).await;
        assert!(heard.iter().any(|(p, _)| *p == mdns::announce(OWN, TTL)));
        r.stop.send(true).unwrap();
        assert_eq!(ended(r).await, Ended::Stopped);
    }

    #[tokio::test]
    async fn a_query_while_probing_is_not_answered() {
        let port = 35369;
        let ear = listener(port);
        let t = Timing {
            port,
            probe_gap: Duration::from_millis(300),
            announce_gap: Duration::from_millis(300),
        };
        let r = start(port, t);
        recv(&ear, Duration::from_secs(1)).await.unwrap();
        ear.send_to(&query(0), group(port)).await.unwrap();
        let (looped, _) = recv(&ear, Duration::from_millis(500)).await.unwrap();
        assert_eq!(looped, query(0));
        // Only probes follow until the probing ends.
        let (next, _) = recv(&ear, Duration::from_millis(500)).await.unwrap();
        assert_eq!(next, mdns::probe(OWN));
        r.stop.send(true).unwrap();
        assert_eq!(ended(r).await, Ended::Stopped);
    }

    #[tokio::test]
    async fn stopped_while_probing_sends_no_goodbye() {
        let port = 35370;
        let ear = listener(port);
        let t = Timing {
            port,
            probe_gap: Duration::from_millis(300),
            announce_gap: Duration::from_millis(300),
        };
        let r = start(port, t);
        recv(&ear, Duration::from_secs(1)).await.unwrap();
        r.stop.send(true).unwrap();
        assert_eq!(ended(r).await, Ended::Stopped);
        let heard = drain(&ear, Duration::from_millis(400), Instant::now()).await;
        assert!(heard.is_empty(), "{heard:?}");
    }

    #[test]
    fn the_rfc_timing_is_5353_250ms_and_one_second() {
        assert_eq!(Timing::RFC.port, 5353);
        assert_eq!(Timing::RFC.probe_gap, Duration::from_millis(250));
        assert_eq!(Timing::RFC.announce_gap, Duration::from_millis(1000));
        assert_eq!((PROBES, ANNOUNCEMENTS), (3, 2));
    }
}
