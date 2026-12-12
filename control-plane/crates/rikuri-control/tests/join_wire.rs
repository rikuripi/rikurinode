//! The node join on the wire (household plan P4): the messages' JSON, each
//! refusal tested, and the channel value over a real loopback TLS connection.
//! Record: docs/build-records/2026-12-11-household-t3-join.md

// The tests sit in a `#[cfg(test)]` module so that clippy.toml's
// `allow-unwrap-in-tests` covers their helpers too, with no `#[allow]` (the
// debt ratchet counts those).
#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use rikuri_control::join::{self, Commit, Proof};
    use rikuri_control::join_wire::{self, Step, WireError};
    use rustls::ServerConfig;
    use rustls_pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer, ServerName};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::{TcpListener, TcpStream};
    use tokio_rustls::{TlsAcceptor, TlsConnector};

    fn steps() -> Vec<Step> {
        let (host, commit) = join::host_start(b"c").unwrap();
        let (_joiner, offer) = join::joiner_start(b"c", &commit).unwrap();
        let (_host, reveal) = host.offer(&offer).unwrap();
        vec![
            Step::Commit(commit),
            Step::Offer(offer),
            Step::Reveal(reveal),
            Step::HostProof(Proof([7; join::PROOF_LEN])),
            Step::JoinerProof(Proof([9; join::PROOF_LEN])),
        ]
    }

    #[test]
    fn every_step_survives_the_wire() {
        for step in steps() {
            let bytes = join_wire::encode(&step);
            assert!(!bytes.is_empty());
            assert!(bytes.len() <= join_wire::MAX_BYTES);
            assert_eq!(join_wire::decode(&bytes), Ok(step));
        }
    }

    #[test]
    fn the_host_and_joiner_proofs_are_different_steps() {
        let proof = Proof([1; join::PROOF_LEN]);
        let host = join_wire::encode(&Step::HostProof(proof.clone()));
        let joiner = join_wire::encode(&Step::JoinerProof(proof));
        assert_ne!(host, joiner);
    }

    fn b64(n: usize) -> String {
        use base64ct::{Base64, Encoding};
        Base64::encode_string(&vec![4u8; n])
    }

    #[test]
    fn a_message_of_the_wrong_shape_is_refused() {
        let p = b64(join::PUBLIC_LEN);
        let n = b64(join::NONCE_LEN);
        let cases: Vec<(String, WireError)> = vec![
            ("not json".into(), WireError::Malformed),
            ("{}".into(), WireError::Malformed),
            (r#"{"step":"unknown"}"#.into(), WireError::Malformed),
            (r#"{"step":"commit"}"#.into(), WireError::Malformed),
            (
                format!(r#"{{"step":"commit","commit":"{}","extra":1}}"#, b64(48)),
                WireError::Malformed,
            ),
            (
                format!(r#"{{"step":"commit","commit":"{}"}}"#, b64(47)),
                WireError::WrongLength,
            ),
            (
                format!(r#"{{"step":"commit","commit":"{}"}}"#, b64(49)),
                WireError::WrongLength,
            ),
            (
                r#"{"step":"commit","commit":"!!!not base64!!!"}"#.into(),
                WireError::Malformed,
            ),
            (
                format!(
                    r#"{{"step":"offer","public":"{}","nonce":"{n}"}}"#,
                    b64(join::PUBLIC_LEN - 1)
                ),
                WireError::WrongLength,
            ),
            (
                format!(
                    r#"{{"step":"reveal","public":"{p}","nonce":"{}"}}"#,
                    b64(join::NONCE_LEN - 1)
                ),
                WireError::WrongLength,
            ),
            (
                format!(r#"{{"step":"host_proof","proof":"{}"}}"#, b64(47)),
                WireError::WrongLength,
            ),
            (
                format!(r#"{{"step":"joiner_proof","proof":"{}"}}"#, b64(49)),
                WireError::WrongLength,
            ),
        ];
        for (text, expected) in cases {
            assert_eq!(join_wire::decode(text.as_bytes()), Err(expected), "{text}");
        }
        // The right shapes, for contrast.
        let good = format!(r#"{{"step":"offer","public":"{p}","nonce":"{n}"}}"#);
        assert!(join_wire::decode(good.as_bytes()).is_ok());
    }

    #[test]
    fn a_message_over_the_size_cap_is_refused_before_it_is_parsed() {
        let mut big = vec![b' '; join_wire::MAX_BYTES + 1];
        let commit = join_wire::encode(&Step::Commit(Commit([1; 48])));
        big[..commit.len()].copy_from_slice(&commit);
        assert_eq!(join_wire::decode(&big), Err(WireError::TooLarge));
        let mut fits = vec![b' '; join_wire::MAX_BYTES];
        fits[..commit.len()].copy_from_slice(&commit);
        assert!(join_wire::decode(&fits).is_ok());
    }

    fn server_config(tls12_only: bool) -> Arc<ServerConfig> {
        let cert =
            rcgen::generate_simple_self_signed(vec!["rikurisetup.local".to_owned()]).unwrap();
        let key = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(cert.signing_key.serialize_der()));
        let chain = vec![CertificateDer::from(cert.cert.der().to_vec())];
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let builder = ServerConfig::builder_with_provider(provider);
        let builder = if tls12_only {
            builder.with_protocol_versions(&[&rustls::version::TLS12])
        } else {
            builder.with_safe_default_protocol_versions()
        }
        .unwrap();
        Arc::new(
            builder
                .with_no_client_auth()
                .with_single_cert(chain, key)
                .unwrap(),
        )
    }

    /// One connection: the host's client to a joiner's server; both sides'
    /// channel values.
    async fn connect(server: Arc<ServerConfig>) -> Result<([u8; 48], [u8; 48]), String> {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let joiner = tokio::spawn(async move {
            let (tcp, _) = listener.accept().await.unwrap();
            let mut tls = TlsAcceptor::from(server)
                .accept(tcp)
                .await
                .map_err(|e| e.to_string())?;
            let value = join_wire::channel(tls.get_ref().1).map_err(|e| e.to_string())?;
            let mut byte = [0u8; 1];
            let _ = tls.read(&mut byte).await;
            Ok::<_, String>(value)
        });
        let tcp = TcpStream::connect(addr).await.unwrap();
        let name = ServerName::try_from("rikurisetup.local").unwrap();
        let host = TlsConnector::from(join_wire::host_client_config())
            .connect(name, tcp)
            .await;
        let mut host = match host {
            Ok(h) => h,
            Err(e) => {
                joiner.abort();
                return Err(e.to_string());
            }
        };
        let host_value = join_wire::channel(host.get_ref().1).map_err(|e| e.to_string())?;
        host.write_all(b"x").await.unwrap();
        let joiner_value = joiner.await.unwrap()?;
        Ok((host_value, joiner_value))
    }

    #[tokio::test]
    async fn both_ends_of_one_connection_get_the_same_channel_value() {
        let server = server_config(false);
        let (host, joiner) = connect(server.clone()).await.unwrap();
        assert_eq!(host, joiner);
        assert_ne!(host, [0u8; 48]);
        // A second connection (as a relay that ends TLS makes) gets another.
        let (again, _) = connect(server).await.unwrap();
        assert_ne!(host, again);
    }

    /// The new node has no household CA yet: the host connects whatever its
    /// certificate, and the join exchange, bound to this channel, decides.
    #[tokio::test]
    async fn the_host_reaches_a_joiner_with_a_certificate_it_cannot_check() {
        assert!(connect(server_config(false)).await.is_ok());
    }

    /// TLS 1.3 only: its exporter is bound to the whole handshake.
    #[tokio::test]
    async fn the_host_refuses_tls_1_2() {
        assert!(connect(server_config(true)).await.is_err());
    }

    /// The label is part of the protocol: both ends must use these bytes.
    #[tokio::test]
    async fn the_channel_value_is_the_exporter_under_the_join_label() {
        assert_eq!(join_wire::EXPORTER_LABEL, b"EXPORTER-rikuri-node-join-v1");
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = server_config(false);
        let joiner = tokio::spawn(async move {
            let (tcp, _) = listener.accept().await.unwrap();
            let mut tls = TlsAcceptor::from(server).accept(tcp).await.unwrap();
            let mut byte = [0u8; 1];
            let _ = tls.read(&mut byte).await;
        });
        let tcp = TcpStream::connect(addr).await.unwrap();
        let name = ServerName::try_from("rikurisetup.local").unwrap();
        let mut host = TlsConnector::from(join_wire::host_client_config())
            .connect(name, tcp)
            .await
            .unwrap();
        let conn = host.get_ref().1;
        let expected = conn
            .export_keying_material([0u8; 48], b"EXPORTER-rikuri-node-join-v1", None)
            .unwrap();
        assert_eq!(join_wire::channel(conn).unwrap(), expected);
        host.write_all(b"x").await.unwrap();
        joiner.await.unwrap();
    }

    /// Every wire refusal has words the page or the screen shows.
    #[test]
    fn every_wire_error_says_what_happened() {
        for (error, text) in [
            (
                WireError::TooLarge,
                "the join message is larger than 2048 bytes",
            ),
            (WireError::Malformed, "the join message is malformed"),
            (
                WireError::WrongLength,
                "a field of the join message has the wrong length",
            ),
            (
                WireError::Exporter,
                "the TLS connection gave no exporter value",
            ),
        ] {
            assert_eq!(error.to_string(), text);
        }
    }
}
