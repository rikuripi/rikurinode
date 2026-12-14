//! The one-time sign-in tickets (household plan P3; §10 question 7, answer
//! 1a): the front door's host issues one for another node of the
//! household, and that node exchanges it once, within 60 s, for its own
//! session; everything else is refused. Through the real HTTPS entry point
//! of two nodes.
//! Record: docs/build-records/2026-12-13-household-t4b-election.md

mod common;

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU64, Ordering};

    use base64ct::{Base64, Base64UrlUnpadded, Encoding};
    use rikuri_control::household::{self, Member, RegistryFile};
    use rikuri_control::message;
    use rikuri_control::node_id;
    use rikuri_control::node_key::{self, NodeKey};
    use rikuri_control::peer_link::{self, PeerDesk};
    use rikuri_control::state::StateDir;
    use rikuri_control::status::unix_now;
    use rikuri_control::{api_router, peer_beat, serve_tls_with_peers, ticket};
    use tokio::net::TcpListener;
    use tokio::sync::watch;

    use super::common::{Node, PASSWORD, Reply, Req, Scratch, claim, ok};

    const PENDING: &str = "44444444-4444-4444-8444-444444444444";
    const REMOVED: &str = "55555555-5555-4555-8555-555555555555";

    struct Claimed {
        node: Node,
        dir: StateDir,
        uuid: String,
        key: NodeKey,
        session: String,
        csrf: String,
    }

    async fn claimed(node: Node) -> Claimed {
        let reply = claim(&node, PASSWORD).await;
        assert_eq!(reply.status, 201, "{}", reply.body);
        let session = reply.session_cookie();
        let csrf = reply.json()["csrf_token"].as_str().unwrap().to_owned();
        let dir = StateDir::open(&node.scratch.0).unwrap();
        let raw = std::fs::read(node.scratch.0.join(node_id::FILE)).unwrap();
        let file: serde_json::Value = serde_json::from_slice(&raw).unwrap();
        let uuid = file["uuid"].as_str().unwrap().to_owned();
        let key = node_key::ensure(&dir).unwrap().0;
        Claimed {
            node,
            dir,
            uuid,
            key,
            session,
            csrf,
        }
    }

    fn member(c: &Claimed, name: &str, joined: u32) -> Member {
        Member {
            uuid: c.uuid.clone(),
            name: name.to_owned(),
            key: Base64::encode_string(c.key.public()),
            joined,
            removed: false,
            pending: false,
        }
    }

    /// A key that is not a node of the household.
    fn stranger_key() -> NodeKey {
        let s = Scratch::new();
        std::fs::create_dir_all(&s.0).unwrap();
        node_key::ensure(&StateDir::open(&s.0).unwrap()).unwrap().0
    }

    /// The household `rikuri01` (a) and `rikuri02` (b), plus a pending and a
    /// removed node, written into both state folders; `a_removed` marks a
    /// as removed in b's copy.
    fn household_of(a: &Claimed, b: &Claimed, a_removed: bool) {
        let other = |uuid: &str, name: &str, joined, removed, pending| Member {
            uuid: uuid.to_owned(),
            name: name.to_owned(),
            // Each its own key: the registry refuses a key held twice.
            key: Base64::encode_string(stranger_key().public()),
            joined,
            removed,
            pending,
        };
        let rest = vec![
            other(PENDING, "rikuri04", 4, false, true),
            other(REMOVED, "rikuri05", 5, true, false),
        ];
        let mut nodes = vec![member(a, "rikuri01", 1), member(b, "rikuri02", 2)];
        nodes.extend(rest);
        a.dir
            .write_json(
                household::FILE,
                &RegistryFile {
                    version: 2,
                    nodes: nodes.clone(),
                },
            )
            .unwrap();
        nodes[0].removed = a_removed;
        b.dir
            .write_json(household::FILE, &RegistryFile { version: 2, nodes })
            .unwrap();
    }

    fn serve(c: &Claimed, clock: fn() -> Option<u64>) -> Arc<PeerDesk> {
        let key = node_key::ensure(&c.dir).unwrap().0;
        let desk = PeerDesk::new(c.dir.clone(), &c.uuid, key, clock);
        assert!(c.node.booted.app.serve_household(Arc::clone(&desk)));
        desk
    }

    /// `c`'s heartbeat listener, feeding `desk` (the desk its pages read),
    /// as the daemon serves it on its HTTPS port.
    async fn hears(c: &Claimed, desk: &Arc<PeerDesk>) -> std::net::SocketAddr {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(serve_tls_with_peers(
            listener,
            c.node.booted.identity.config.clone(),
            api_router(c.node.booted.app.clone()),
            Arc::clone(desk),
            std::future::pending(),
        ));
        addr
    }

    /// `from` (through its desk) tells the node `to`, listening at `addr`,
    /// whether it hosts `rikuri.local`; the beat is accepted there.
    async fn beat(from: &PeerDesk, addr: std::net::SocketAddr, to: &Claimed, hosting: bool) {
        peer_link::send(from, addr, &to.uuid, hosting)
            .await
            .unwrap();
    }

    async fn ask(c: &Claimed, node: &str) -> Reply {
        ok(
            &c.node,
            Req::post("/api/household/ticket", serde_json::json!({ "node": node }))
                .cookie(&c.session)
                .csrf(&c.csrf),
        )
        .await
    }

    /// The ticket in an issued link, after `#`.
    fn ticket_of(reply: &Reply, name: &str) -> String {
        assert_eq!(reply.status, 201, "{}", reply.body);
        let url = reply.json()["url"].as_str().unwrap().to_owned();
        let prefix = format!("https://{name}.local/ticket#");
        assert!(url.starts_with(&prefix), "{url}");
        url[prefix.len()..].to_owned()
    }

    async fn exchange(c: &Claimed, ticket: &str) -> Reply {
        ok(
            &c.node,
            Req::post(
                "/api/session/ticket",
                serde_json::json!({ "ticket": ticket }),
            ),
        )
        .await
    }

    fn refused(reply: &Reply) {
        assert_eq!(reply.status, 401, "{}", reply.body);
        assert_eq!(reply.body, r#"{"error":"sign-in refused"}"#);
        assert!(reply.header("set-cookie").is_none());
    }

    #[tokio::test]
    async fn a_ticket_from_the_host_signs_the_owner_in_once_at_the_node_it_names() {
        let a = claimed(Node::start().await).await;
        let b = claimed(Node::start().await).await;
        household_of(&a, &b, false);
        let a_desk = serve(&a, unix_now);
        let b_desk = serve(&b, unix_now);
        let (_hosting, rx) = watch::channel(true);
        assert!(a.node.booted.app.open_front_door(rx));
        // b hears a hosting `rikuri.local` (verifier I1 at cb2dd57).
        beat(&a_desk, hears(&b, &b_desk).await, &b, true).await;
        let t = ticket_of(&ask(&a, "rikuri02").await, "rikuri02");
        assert!(t.len() <= ticket::MAX_TEXT);
        let opened = exchange(&b, &t).await;
        assert_eq!(opened.status, 201, "{}", opened.body);
        let session = opened.session_cookie();
        assert!(opened.json()["csrf_token"].is_string());
        let me = ok(&b.node, Req::get("/api/session").cookie(&session)).await;
        assert_eq!(me.status, 200, "{}", me.body);
        // Single use.
        refused(&exchange(&b, &t).await);
        // A ticket names one node: b's ticket opens nothing at a.
        let t = ticket_of(&ask(&a, "rikuri02").await, "rikuri02");
        refused(&exchange(&a, &t).await);
        a.node.stop().await;
        b.node.stop().await;
    }

    #[tokio::test]
    async fn the_host_issues_tickets_only_while_it_hosts_for_another_current_node() {
        let a = claimed(Node::start().await).await;
        let b = claimed(Node::start().await).await;
        // The daemon did not serve the household.
        let unserved = ask(&a, "rikuri02").await;
        assert_eq!(unserved.status, 503, "{}", unserved.body);
        serve(&a, unix_now);
        // Not signed in, or no CSRF token.
        let anonymous = ok(
            &a.node,
            Req::post(
                "/api/household/ticket",
                serde_json::json!({ "node": "rikuri02" }),
            ),
        )
        .await;
        assert_eq!(anonymous.status, 401, "{}", anonymous.body);
        let no_csrf = ok(
            &a.node,
            Req::post(
                "/api/household/ticket",
                serde_json::json!({ "node": "rikuri02" }),
            )
            .cookie(&a.session),
        )
        .await;
        assert_eq!(no_csrf.status, 403, "{}", no_csrf.body);
        // Not hosting: never given the flag, then given it unset.
        let not_host = ask(&a, "rikuri02").await;
        assert_eq!(not_host.status, 409, "{}", not_host.body);
        let (hosting, rx) = watch::channel(false);
        assert!(a.node.booted.app.open_front_door(rx));
        let not_host = ask(&a, "rikuri02").await;
        assert_eq!(not_host.status, 409, "{}", not_host.body);
        assert_eq!(
            not_host.body,
            r#"{"error":"this node does not answer rikuri.local now"}"#
        );
        hosting.send_replace(true);
        // Hosting, but no household yet.
        let alone = ask(&a, "rikuri02").await;
        assert_eq!(alone.status, 409, "{}", alone.body);
        household_of(&a, &b, false);
        // This node itself, a pending, a removed and an unknown node, and a
        // name in another case: no ticket.
        for name in ["rikuri01", "rikuri04", "rikuri05", "rikuri03", "RIKURI02"] {
            let none = ask(&a, name).await;
            assert_eq!(none.status, 404, "{name}: {}", none.body);
            assert_eq!(none.body, r#"{"error":"no such node in this household"}"#);
        }
        ticket_of(&ask(&a, "rikuri02").await, "rikuri02");
        // A damaged registry is refused, never read as no household.
        std::fs::write(a.node.scratch.0.join(household::FILE), b"{not json").unwrap();
        let damaged = ask(&a, "rikuri02").await;
        assert_eq!(damaged.status, 500, "{}", damaged.body);
        a.node.stop().await;
        b.node.stop().await;
    }

    static AHEAD: AtomicU64 = AtomicU64::new(0);

    fn ahead() -> Option<u64> {
        unix_now().map(|t| t + AHEAD.load(Ordering::SeqCst))
    }

    /// A sealed message from `from` to `to` of `kind` with `payload`, as a
    /// ticket travels.
    fn forged(
        key: &NodeKey,
        from: &str,
        to: &str,
        sent: u64,
        kind: &str,
        payload: serde_json::Value,
    ) -> String {
        let m = message::new(from, to, sent, kind, payload).unwrap();
        Base64UrlUnpadded::encode_string(&message::seal(key, &m).unwrap())
    }

    #[tokio::test]
    async fn a_ticket_that_is_late_forged_altered_or_not_a_ticket_is_refused() {
        let a = claimed(Node::start().await).await;
        let b = claimed(Node::start_over_with_clock(Scratch::new(), ahead).await).await;
        // b's desk not served yet: refused as unavailable, never admitted.
        let now = unix_now().unwrap();
        let good = ticket::make(&a.key, &a.uuid, &b.uuid, now).unwrap();
        let unserved = exchange(&b, &good).await;
        assert_eq!(unserved.status, 503, "{}", unserved.body);
        let b_desk = serve(&b, ahead);
        // No household at b yet.
        refused(&exchange(&b, &good).await);
        household_of(&a, &b, false);
        // b hears a hosting, so each refusal below is the ticket's own
        // (verifier I1 at cb2dd57: a ticket is taken only from the host).
        let a_key = node_key::load(&a.dir).unwrap().unwrap();
        let a_desk = PeerDesk::new(a.dir.clone(), &a.uuid, a_key, ahead);
        beat(&a_desk, hears(&b, &b_desk).await, &b, true).await;
        let alter = |t: &str| {
            let mut bytes = Base64UrlUnpadded::decode_vec(t).unwrap();
            let at = bytes.len() / 2;
            bytes[at] ^= 0x01;
            Base64UrlUnpadded::encode_string(&bytes)
        };
        let stranger = stranger_key();
        let cases = [
            ("altered", alter(&good)),
            ("not base64url", format!("{good}=")),
            ("padded base64", Base64::encode_string(b"{}")),
            ("empty", String::new()),
            ("too long", "A".repeat(ticket::MAX_TEXT + 1)),
            (
                "signed by a key that is not a's",
                forged(
                    &stranger,
                    &a.uuid,
                    &b.uuid,
                    now,
                    ticket::KIND,
                    serde_json::json!({}),
                ),
            ),
            (
                "a heartbeat",
                Base64UrlUnpadded::encode_string(
                    &peer_beat::make(&a.key, &a.uuid, &b.uuid, now, true).unwrap(),
                ),
            ),
            (
                "a payload that is not {}",
                forged(
                    &a.key,
                    &a.uuid,
                    &b.uuid,
                    now,
                    ticket::KIND,
                    serde_json::json!({"x": 1}),
                ),
            ),
            (
                "a list payload",
                forged(
                    &a.key,
                    &a.uuid,
                    &b.uuid,
                    now,
                    ticket::KIND,
                    serde_json::json!([]),
                ),
            ),
            (
                "from a pending node",
                forged(
                    &stranger,
                    PENDING,
                    &b.uuid,
                    now,
                    ticket::KIND,
                    serde_json::json!({}),
                ),
            ),
            (
                "from a removed node",
                forged(
                    &stranger,
                    REMOVED,
                    &b.uuid,
                    now,
                    ticket::KIND,
                    serde_json::json!({}),
                ),
            ),
            (
                "from b itself",
                forged(
                    &b.key,
                    &b.uuid,
                    &b.uuid,
                    now,
                    ticket::KIND,
                    serde_json::json!({}),
                ),
            ),
        ];
        for (what, t) in cases {
            let reply = exchange(&b, &t).await;
            assert_eq!(reply.status, 401, "{what}: {}", reply.body);
            refused(&reply);
        }
        // Not yet used by any of those: the good ticket still opens.
        let opened = exchange(&b, &good).await;
        assert_eq!(opened.status, 201, "{}", opened.body);
        // A removed issuer: refused.
        household_of(&a, &b, true);
        let from_removed = ticket::make(&a.key, &a.uuid, &b.uuid, now).unwrap();
        refused(&exchange(&b, &from_removed).await);
        household_of(&a, &b, false);
        // 61 s later than issued: refused; one made then still opens.
        let late = ticket::make(&a.key, &a.uuid, &b.uuid, unix_now().unwrap()).unwrap();
        AHEAD.store(61, Ordering::SeqCst);
        refused(&exchange(&b, &late).await);
        let fresh = ticket::make(&a.key, &a.uuid, &b.uuid, ahead().unwrap()).unwrap();
        let opened = exchange(&b, &fresh).await;
        assert_eq!(opened.status, 201, "{}", opened.body);
        // An unreadable record of seen messages is an error, never an
        // admission.
        let next = ticket::make(&a.key, &a.uuid, &b.uuid, ahead().unwrap()).unwrap();
        std::fs::write(b.node.scratch.0.join(message::SEEN_FILE), b"{not json").unwrap();
        let broken = exchange(&b, &next).await;
        assert_eq!(broken.status, 500, "{}", broken.body);
        assert!(broken.header("set-cookie").is_none());
        // A damaged registry likewise.
        std::fs::write(b.node.scratch.0.join(household::FILE), b"{not json").unwrap();
        let damaged = exchange(&b, &next).await;
        assert_eq!(damaged.status, 500, "{}", damaged.body);
        a.node.stop().await;
        b.node.stop().await;
    }

    /// Each refusal is the one its log line names (the page's reply is the
    /// same for all of them).
    #[tokio::test]
    async fn the_reader_names_each_refusal() {
        use ticket::TicketError as T;
        let a = claimed(Node::start().await).await;
        let b = claimed(Node::start().await).await;
        household_of(&a, &b, false);
        let registry = household::load(&b.dir, &b.uuid, b.key.public())
            .unwrap()
            .unwrap();
        let now = unix_now().unwrap();
        let read = |t: &str| ticket::read(&b.dir, &registry, t, now);
        // The cap, at its boundary: one over is refused unread; at the cap
        // it is decoded (and is no message).
        assert!(matches!(
            read(&"A".repeat(ticket::MAX_TEXT + 1)),
            Err(T::TooLong)
        ));
        assert!(matches!(
            read(&"A".repeat(ticket::MAX_TEXT)),
            Err(T::Refused(message::Refused::Malformed))
        ));
        assert!(matches!(read("e30="), Err(T::NotBase64)));
        let beat = Base64UrlUnpadded::encode_string(
            &peer_beat::make(&a.key, &a.uuid, &b.uuid, now, true).unwrap(),
        );
        assert!(matches!(read(&beat), Err(T::WrongKind)));
        for payload in [
            serde_json::json!({"x": 1}),
            serde_json::json!([]),
            serde_json::json!(null),
            serde_json::json!("{}"),
        ] {
            let t = forged(&a.key, &a.uuid, &b.uuid, now, ticket::KIND, payload.clone());
            assert!(matches!(read(&t), Err(T::BadPayload)), "{payload}");
        }
        let to_a = ticket::make(&a.key, &a.uuid, &a.uuid, now).unwrap();
        assert!(matches!(
            read(&to_a),
            Err(T::Refused(message::Refused::NotForThisNode))
        ));
        let good = ticket::make(&a.key, &a.uuid, &b.uuid, now).unwrap();
        assert_eq!(read(&good).unwrap(), a.uuid);
        assert!(matches!(
            read(&good),
            Err(T::Refused(message::Refused::Replayed))
        ));
        a.node.stop().await;
        b.node.stop().await;
    }

    /// The clock of the nodes in the test below: frozen at its first
    /// reading, and moved on as a whole, so the 90-second edge is exact.
    static LATER: AtomicU64 = AtomicU64::new(0);
    static BASE: std::sync::OnceLock<u64> = std::sync::OnceLock::new();

    fn later() -> Option<u64> {
        let base = *BASE.get_or_init(|| unix_now().unwrap());
        Some(base + LATER.load(Ordering::SeqCst))
    }

    /// A ticket for `rikuri02` issued by `c`'s own API.
    async fn issued_by(c: &Claimed) -> String {
        ticket_of(&ask(c, "rikuri02").await, "rikuri02")
    }

    /// `t` opens a session at `b` that `b` then knows.
    async fn opens(b: &Claimed, t: &str) {
        let opened = exchange(b, t).await;
        assert_eq!(opened.status, 201, "{}", opened.body);
        let me = ok(
            &b.node,
            Req::get("/api/session").cookie(&opened.session_cookie()),
        )
        .await;
        assert_eq!(me.status, 200, "{}", me.body);
    }

    /// Verifier finding I1 at cb2dd57 (owner, 2026-12-14): a node takes a
    /// ticket only from the node it itself sees hosting `rikuri.local`
    /// under the election's rule. A ticket from any other current node,
    /// from a host it has not heard, from a node that has just given the
    /// name up, or from one that fell silent, is refused with no session.
    #[tokio::test]
    async fn a_ticket_is_taken_only_from_the_node_this_node_sees_hosting() {
        let a = claimed(Node::start_over_with_clock(Scratch::new(), later).await).await;
        let b = claimed(Node::start_over_with_clock(Scratch::new(), later).await).await;
        let c = claimed(Node::start_over_with_clock(Scratch::new(), later).await).await;
        let nodes = vec![
            member(&a, "rikuri01", 1),
            member(&b, "rikuri02", 2),
            member(&c, "rikuri03", 3),
        ];
        for n in [&a, &b, &c] {
            n.dir
                .write_json(
                    household::FILE,
                    &RegistryFile {
                        version: 2,
                        nodes: nodes.clone(),
                    },
                )
                .unwrap();
        }
        let a_desk = serve(&a, later);
        let b_desk = serve(&b, later);
        let c_desk = serve(&c, later);
        let at_b = hears(&b, &b_desk).await;
        // a and c each believe they host, so each issues tickets; b does
        // not host.
        let (_a_hosts, rx) = watch::channel(true);
        assert!(a.node.booted.app.open_front_door(rx));
        let (_c_hosts, rx) = watch::channel(true);
        assert!(c.node.booted.app.open_front_door(rx));
        let (b_hosts, rx) = watch::channel(false);
        assert!(b.node.booted.app.open_front_door(rx));
        // b has heard no host: its view and a's disagree, so refused.
        refused(&exchange(&b, &issued_by(&a).await).await);
        // b hears a hosting and c not: c's ticket (issued by its own API,
        // or signed by hand with its key, as a compromised node could) is
        // refused; a's opens a session.
        beat(&a_desk, at_b, &b, true).await;
        beat(&c_desk, at_b, &b, false).await;
        refused(&exchange(&b, &issued_by(&c).await).await);
        let by_hand = ticket::make(&c.key, &c.uuid, &b.uuid, later().unwrap()).unwrap();
        refused(&exchange(&b, &by_hand).await);
        opens(&b, &issued_by(&a).await).await;
        // Two hosts heard (a network that was split): the lower join
        // number, a, is the host; c's ticket is still refused.
        beat(&c_desk, at_b, &b, true).await;
        refused(&exchange(&b, &issued_by(&c).await).await);
        opens(&b, &issued_by(&a).await).await;
        // a gives the name up: a ticket it issued while it hosted is
        // refused now, and c, the one host heard, is taken.
        let issued_while_host = issued_by(&a).await;
        beat(&a_desk, at_b, &b, false).await;
        refused(&exchange(&b, &issued_while_host).await);
        refused(&exchange(&b, &issued_by(&a).await).await);
        opens(&b, &issued_by(&c).await).await;
        // b hosts too, with a lower join number than c: b is the host in
        // its own view, so c's ticket is refused.
        b_hosts.send_replace(true);
        refused(&exchange(&b, &issued_by(&c).await).await);
        b_hosts.send_replace(false);
        opens(&b, &issued_by(&c).await).await;
        // c falls silent: at 89 seconds it is still heard and taken; at 90
        // no host is heard, and its ticket is refused.
        LATER.store(89, Ordering::SeqCst);
        opens(&b, &issued_by(&c).await).await;
        LATER.store(90, Ordering::SeqCst);
        refused(&exchange(&b, &issued_by(&c).await).await);
        // Heard again: taken again.
        beat(&c_desk, at_b, &b, true).await;
        opens(&b, &issued_by(&c).await).await;
        a.node.stop().await;
        b.node.stop().await;
        c.node.stop().await;
    }
}
