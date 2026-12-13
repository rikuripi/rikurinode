// Node-to-node TLS (household plan P5): mutual TLS 1.3 where each side is
// accepted only by its pinned node key from the registry, over a real
// loopback connection: who is accepted, and every refusal.
// Record: docs/build-records/2026-12-13-household-t4b-election.md

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;
    use std::sync::{Arc, Mutex};

    use base64ct::{Base64, Encoding};
    use rikuri_control::household::{self, Member, Registry, RegistryFile};
    use rikuri_control::node_key::{self, NodeKey};
    use rikuri_control::peer_tls::{PEER_ALPN, Peers, client_config, peer_of, server_config, spki};
    use rikuri_control::state::StateDir;
    use rustls::client::AlwaysResolvesClientRawPublicKeys;
    use rustls::client::ResolvesClientCert;
    use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
    use rustls::server::AlwaysResolvesServerRawPublicKeys;
    use rustls::server::danger::{ClientCertVerified, ClientCertVerifier};
    use rustls::sign::CertifiedKey;
    use rustls::{
        ClientConfig, DigitallySignedStruct, DistinguishedName, ServerConfig, SignatureScheme,
    };
    use rustls_pki_types::{
        CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer, ServerName, UnixTime,
    };
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::{TcpListener, TcpStream};
    use tokio_rustls::{TlsAcceptor, TlsConnector};

    const UUIDS: [&str; 4] = [
        "11111111-1111-4111-8111-111111111111",
        "22222222-2222-4222-8222-222222222222",
        "33333333-3333-4333-8333-333333333333",
        "44444444-4444-4444-8444-444444444444",
    ];

    fn key(name: &str) -> NodeKey {
        let d: PathBuf = std::env::temp_dir().join(format!(
            "rikuri-peer-tls-{name}-{}-{}",
            std::process::id(),
            rand_suffix()
        ));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        node_key::ensure(&StateDir::open(&d).unwrap()).unwrap().0
    }

    fn rand_suffix() -> String {
        rikuri_control::random::hex(&rikuri_control::random::bytes::<8>().unwrap())
    }

    fn member(i: usize, key: &NodeKey, removed: bool, pending: bool) -> Member {
        Member {
            uuid: UUIDS[i].to_owned(),
            name: format!("node{}", i + 1),
            key: Base64::encode_string(key.public()),
            joined: (i + 1) as u32,
            removed,
            pending,
        }
    }

    /// Four nodes: 0 and 1 current, 2 removed, 3 pending; seen from `me`.
    struct House {
        keys: Vec<NodeKey>,
    }

    impl House {
        fn new() -> Self {
            House {
                keys: (0..4).map(|i| key(&format!("n{i}"))).collect(),
            }
        }

        fn registry(&self, me: usize, flags: [(bool, bool); 4]) -> Registry {
            let nodes = (0..4)
                .map(|i| member(i, &self.keys[i], flags[i].0, flags[i].1))
                .collect();
            household::check(
                RegistryFile { version: 2, nodes },
                UUIDS[me],
                self.keys[me].public(),
            )
            .unwrap()
        }

        fn normal(&self, me: usize) -> Registry {
            self.registry(
                me,
                [(false, false), (false, false), (true, false), (false, true)],
            )
        }
    }

    /// A registry that can change between handshakes, as the file can.
    #[derive(Debug)]
    struct Live(Mutex<Registry>);

    impl Peers for Live {
        fn who(&self, point: &[u8]) -> Option<String> {
            self.0.lock().unwrap().who(point)
        }
    }

    /// One handshake over loopback TCP. Ok: the peer the server learnt and
    /// the ALPN protocol; Err: which side failed.
    async fn handshake(
        server_key: &NodeKey,
        peers: Arc<dyn Peers>,
        client: Arc<ClientConfig>,
    ) -> Result<(Option<String>, Option<Vec<u8>>), &'static str> {
        let config = server_config(server_key, peers.clone()).unwrap();
        handshake_with(config, peers, client).await
    }

    async fn handshake_with(
        config: Arc<ServerConfig>,
        peers: Arc<dyn Peers>,
        client: Arc<ClientConfig>,
    ) -> Result<(Option<String>, Option<Vec<u8>>), &'static str> {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (tcp, _) = listener.accept().await.unwrap();
            let mut tls = TlsAcceptor::from(config)
                .accept(tcp)
                .await
                .map_err(|_| "server")?;
            let who = peer_of(tls.get_ref().1, peers.as_ref());
            let alpn = tls.get_ref().1.alpn_protocol().map(<[u8]>::to_vec);
            let mut buf = [0u8; 4];
            tls.read_exact(&mut buf).await.map_err(|_| "server read")?;
            tls.write_all(b"pong").await.map_err(|_| "server write")?;
            tls.shutdown().await.ok();
            Ok::<_, &'static str>((who, alpn, buf))
        });
        let tcp = TcpStream::connect(addr).await.unwrap();
        let name = ServerName::try_from("peer.rikuri.invalid").unwrap();
        let client_side = async {
            let mut tls = TlsConnector::from(client)
                .connect(name, tcp)
                .await
                .map_err(|_| "client")?;
            tls.write_all(b"ping").await.map_err(|_| "client write")?;
            let mut buf = [0u8; 4];
            tls.read_exact(&mut buf).await.map_err(|_| "client read")?;
            Ok::<_, &'static str>(buf)
        };
        let client_result = client_side.await;
        let server_result = server.await.unwrap();
        // TLS 1.3: the server checks the client's certificate after the
        // client thinks the handshake is done, so a refused client fails on
        // its first read. A client that refuses the server's key fails in
        // its handshake, and the server then sees the alert: the client's
        // handshake error is reported first, as the cause.
        if client_result == Err("client") {
            return Err("client");
        }
        let (who, alpn, ping) = server_result?;
        let pong = client_result?;
        assert_eq!((&ping, &pong), (b"ping", b"pong"));
        Ok((who, alpn))
    }

    #[tokio::test]
    async fn two_current_nodes_accept_each_other_and_the_server_learns_who() {
        let h = House::new();
        let peers: Arc<dyn Peers> = Arc::new(h.normal(0));
        let client = client_config(&h.keys[1], h.keys[0].public()).unwrap();
        let (who, alpn) = handshake(&h.keys[0], peers, client).await.unwrap();
        assert_eq!(who.as_deref(), Some(UUIDS[1]));
        assert_eq!(alpn.as_deref(), Some(PEER_ALPN));
    }

    #[tokio::test]
    async fn a_key_the_registry_does_not_list_is_refused() {
        let h = House::new();
        let stranger = key("stranger");
        let peers: Arc<dyn Peers> = Arc::new(h.normal(0));
        let client = client_config(&stranger, h.keys[0].public()).unwrap();
        assert!(handshake(&h.keys[0], peers, client).await.is_err());
    }

    #[tokio::test]
    async fn a_removed_or_pending_node_is_refused() {
        let h = House::new();
        for i in [2, 3] {
            let peers: Arc<dyn Peers> = Arc::new(h.normal(0));
            let client = client_config(&h.keys[i], h.keys[0].public()).unwrap();
            assert!(
                handshake(&h.keys[0], peers, client).await.is_err(),
                "node {i}"
            );
        }
    }

    #[tokio::test]
    async fn this_nodes_own_key_is_not_a_peer() {
        let h = House::new();
        let peers: Arc<dyn Peers> = Arc::new(h.normal(0));
        let client = client_config(&h.keys[0], h.keys[0].public()).unwrap();
        assert!(handshake(&h.keys[0], peers, client).await.is_err());
    }

    #[tokio::test]
    async fn the_client_refuses_a_server_with_another_key() {
        let h = House::new();
        // Node 1 means to call node 0, but the server holds another key;
        // that server would accept node 1 as a client, so only the client's
        // check of the server's key can refuse it.
        let peers: Arc<dyn Peers> = Arc::new(h.normal(0));
        let client = client_config(&h.keys[1], h.keys[0].public()).unwrap();
        let other = key("impostor");
        assert_eq!(handshake(&other, peers, client).await, Err("client"));
    }

    #[tokio::test]
    async fn a_client_without_a_node_key_is_refused() {
        let h = House::new();
        let peers: Arc<dyn Peers> = Arc::new(h.normal(0));
        // The join's client: TLS 1.3, any server certificate, no client key.
        let client = rikuri_control::join_wire::host_client_config();
        assert!(handshake(&h.keys[0], peers, client).await.is_err());
    }

    #[tokio::test]
    async fn a_node_removed_after_one_call_is_refused_on_the_next() {
        let h = House::new();
        let live = Arc::new(Live(Mutex::new(h.normal(0))));
        let peers: Arc<dyn Peers> = live.clone();
        let client = client_config(&h.keys[1], h.keys[0].public()).unwrap();
        assert!(
            handshake(&h.keys[0], peers.clone(), client.clone())
                .await
                .is_ok()
        );
        *live.0.lock().unwrap() = h.registry(
            0,
            [(false, false), (true, false), (true, false), (false, true)],
        );
        assert!(handshake(&h.keys[0], peers, client).await.is_err());
    }

    #[test]
    fn the_registry_names_only_current_other_nodes() {
        let h = House::new();
        let r = h.normal(0);
        assert_eq!(r.who(h.keys[1].public()).as_deref(), Some(UUIDS[1]));
        assert_eq!(r.who(h.keys[0].public()), None, "this node");
        assert_eq!(r.who(h.keys[2].public()), None, "removed");
        assert_eq!(r.who(h.keys[3].public()), None, "pending");
        assert_eq!(r.who(key("x").public()), None, "unknown");
        assert_eq!(r.who(&[]), None);
    }

    // ---- a key presented by someone who does not hold it ------------------

    /// A P-384 key nobody pinned, for TLS.
    fn forger() -> Arc<dyn rustls::sign::SigningKey> {
        use ring::signature::{ECDSA_P384_SHA384_ASN1_SIGNING, EcdsaKeyPair};
        let der = EcdsaKeyPair::generate_pkcs8(
            &ECDSA_P384_SHA384_ASN1_SIGNING,
            &ring::rand::SystemRandom::new(),
        )
        .unwrap();
        rustls::crypto::ring::sign::any_ecdsa_type(&PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(
            der.as_ref().to_vec(),
        )))
        .unwrap()
    }

    /// `point`'s raw public key, with a signing key that is not its own.
    fn forged(point: &[u8]) -> Arc<CertifiedKey> {
        Arc::new(CertifiedKey::new(
            vec![CertificateDer::from(spki(point))],
            forger(),
        ))
    }

    /// A client check that takes any raw public key: the forger's own
    /// client, so only the server's checks can stop it.
    #[derive(Debug)]
    struct AnyRawKey;

    impl ServerCertVerifier for AnyRawKey {
        fn verify_server_cert(
            &self,
            _: &CertificateDer<'_>,
            _: &[CertificateDer<'_>],
            _: &ServerName<'_>,
            _: &[u8],
            _: UnixTime,
        ) -> Result<ServerCertVerified, rustls::Error> {
            Ok(ServerCertVerified::assertion())
        }
        fn verify_tls12_signature(
            &self,
            _: &[u8],
            _: &CertificateDer<'_>,
            _: &DigitallySignedStruct,
        ) -> Result<HandshakeSignatureValid, rustls::Error> {
            Ok(HandshakeSignatureValid::assertion())
        }
        fn verify_tls13_signature(
            &self,
            _: &[u8],
            _: &CertificateDer<'_>,
            _: &DigitallySignedStruct,
        ) -> Result<HandshakeSignatureValid, rustls::Error> {
            Ok(HandshakeSignatureValid::assertion())
        }
        fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
            vec![SignatureScheme::ECDSA_NISTP384_SHA384]
        }
        fn requires_raw_public_keys(&self) -> bool {
            true
        }
    }

    #[tokio::test]
    async fn a_client_showing_a_peers_key_without_holding_it_is_refused() {
        let h = House::new();
        let peers: Arc<dyn Peers> = Arc::new(h.normal(0));
        let mut client = ClientConfig::builder()
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(AnyRawKey))
            .with_client_cert_resolver(Arc::new(AlwaysResolvesClientRawPublicKeys::new(forged(
                h.keys[1].public(),
            ))));
        client.alpn_protocols = vec![PEER_ALPN.to_vec()];
        assert!(
            handshake(&h.keys[0], peers, Arc::new(client))
                .await
                .is_err()
        );
    }

    /// A server check that takes any raw public key from a client: the
    /// forger's own server, so only the client's checks can stop it.
    #[derive(Debug)]
    struct AnyRawClient;

    impl ClientCertVerifier for AnyRawClient {
        fn root_hint_subjects(&self) -> &[DistinguishedName] {
            &[]
        }
        fn verify_client_cert(
            &self,
            _: &CertificateDer<'_>,
            _: &[CertificateDer<'_>],
            _: UnixTime,
        ) -> Result<ClientCertVerified, rustls::Error> {
            Ok(ClientCertVerified::assertion())
        }
        fn verify_tls12_signature(
            &self,
            _: &[u8],
            _: &CertificateDer<'_>,
            _: &DigitallySignedStruct,
        ) -> Result<HandshakeSignatureValid, rustls::Error> {
            Ok(HandshakeSignatureValid::assertion())
        }
        fn verify_tls13_signature(
            &self,
            _: &[u8],
            _: &CertificateDer<'_>,
            _: &DigitallySignedStruct,
        ) -> Result<HandshakeSignatureValid, rustls::Error> {
            Ok(HandshakeSignatureValid::assertion())
        }
        fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
            vec![SignatureScheme::ECDSA_NISTP384_SHA384]
        }
        fn requires_raw_public_keys(&self) -> bool {
            true
        }
    }

    /// A server presenting `key` and taking any client.
    fn lenient_server(key: Arc<CertifiedKey>) -> Arc<ServerConfig> {
        let mut server = ServerConfig::builder()
            .with_client_cert_verifier(Arc::new(AnyRawClient))
            .with_cert_resolver(Arc::new(AlwaysResolvesServerRawPublicKeys::new(key)));
        server.alpn_protocols = vec![PEER_ALPN.to_vec()];
        Arc::new(server)
    }

    #[tokio::test]
    async fn a_server_showing_the_pinned_key_without_holding_it_is_refused() {
        let h = House::new();
        let peers: Arc<dyn Peers> = Arc::new(h.normal(0));
        let client = client_config(&h.keys[1], h.keys[0].public()).unwrap();
        // Everything but the signature is accepted: the key shown is the
        // pinned one and the server takes any client (mutant P02, the
        // client's signature check removed, makes this handshake succeed).
        let forged = forged(h.keys[0].public());
        assert_eq!(
            handshake_with(lenient_server(forged), peers, client).await,
            Err("client")
        );
    }

    /// A client that speaks raw public keys but has none to show: it sends
    /// an empty Certificate message.
    #[derive(Debug)]
    struct NoKey;

    impl ResolvesClientCert for NoKey {
        fn resolve(&self, _: &[&[u8]], _: &[SignatureScheme]) -> Option<Arc<CertifiedKey>> {
            None
        }
        fn has_certs(&self) -> bool {
            false
        }
        fn only_raw_public_keys(&self) -> bool {
            true
        }
    }

    #[tokio::test]
    async fn a_client_offering_no_key_is_refused() {
        let h = House::new();
        let peers: Arc<dyn Peers> = Arc::new(h.normal(0));
        let mut client = ClientConfig::builder()
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(AnyRawKey))
            .with_client_cert_resolver(Arc::new(NoKey));
        client.alpn_protocols = vec![PEER_ALPN.to_vec()];
        assert!(
            handshake(&h.keys[0], peers, Arc::new(client))
                .await
                .is_err()
        );
    }

    #[test]
    fn the_spki_of_a_p384_point_is_these_bytes() {
        let point: Vec<u8> = std::iter::once(4u8).chain(1..=96).collect();
        let mut want = vec![
            0x30, 0x76, 0x30, 0x10, 0x06, 0x07, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x02, 0x01, 0x06,
            0x05, 0x2b, 0x81, 0x04, 0x00, 0x22, 0x03, 0x62, 0x00,
        ];
        want.extend_from_slice(&point);
        assert_eq!(spki(&point), want);
    }
}
