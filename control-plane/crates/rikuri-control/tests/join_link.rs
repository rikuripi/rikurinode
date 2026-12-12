//! The node join over a real loopback TLS connection (household plan P4):
//! the host's and the new node's drivers run the four steps, the owner's
//! confirmation of the check gates the host's proof, and each refusal ends
//! the join visibly.
//! Record: docs/build-records/2026-12-11-household-t3-join.md

// The tests sit in a `#[cfg(test)]` module so that clippy.toml's
// `allow-unwrap-in-tests` covers their helpers too, with no `#[allow]` (the
// debt ratchet counts those).
#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use rikuri_control::join::{Check, Code, CodeGate, SessionKey};
    use rikuri_control::join_link::{self, LinkError};
    use rikuri_control::join_wire::{self, Step};
    use rustls::ServerConfig;
    use rustls_pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer, ServerName};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::{TcpListener, TcpStream};
    use tokio_rustls::{TlsAcceptor, TlsConnector};

    const MADE: u64 = 1_800_000_000;

    fn server_config() -> Arc<ServerConfig> {
        let cert =
            rcgen::generate_simple_self_signed(vec!["rikurisetup.local".to_owned()]).unwrap();
        let key = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(cert.signing_key.serialize_der()));
        let chain = vec![CertificateDer::from(cert.cert.der().to_vec())];
        Arc::new(
            ServerConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
                .with_safe_default_protocol_versions()
                .unwrap()
                .with_no_client_auth()
                .with_single_cert(chain, key)
                .unwrap(),
        )
    }

    struct Outcome {
        host: Result<SessionKey, LinkError>,
        joiner: Result<SessionKey, LinkError>,
        host_check: Option<Check>,
        joiner_check: Option<Check>,
    }

    /// One join: the new node with `gate`, the host typing `typed` and the owner
    /// answering `confirm` when shown the check.
    async fn join_once(gate: Arc<CodeGate>, typed: &str, confirm: bool) -> Outcome {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let joiner_seen = Arc::new(Mutex::new(None));
        let seen = joiner_seen.clone();
        let joiner = tokio::spawn(async move {
            let (tcp, _) = listener.accept().await.unwrap();
            let mut tls = TlsAcceptor::from(server_config())
                .accept(tcp)
                .await
                .unwrap();
            let channel = join_wire::channel(tls.get_ref().1).unwrap();
            join_link::joiner(
                &mut tls,
                channel,
                &gate,
                || MADE + 1,
                |check| {
                    *seen.lock().unwrap() = Some(check);
                },
            )
            .await
        });
        let tcp = TcpStream::connect(addr).await.unwrap();
        let name = ServerName::try_from("rikurisetup.local").unwrap();
        let mut tls = TlsConnector::from(join_wire::host_client_config())
            .connect(name, tcp)
            .await
            .unwrap();
        let channel = join_wire::channel(tls.get_ref().1).unwrap();
        let code = Code::parse(typed).unwrap();
        let host_seen = Arc::new(Mutex::new(None));
        let hs = host_seen.clone();
        let host = join_link::host(&mut tls, channel, &code, |check| {
            *hs.lock().unwrap() = Some(check);
            async move { confirm }
        })
        .await;
        drop(tls);
        let joiner = joiner.await.unwrap();
        let host_check = *host_seen.lock().unwrap();
        let joiner_check = *joiner_seen.lock().unwrap();
        Outcome {
            host,
            joiner,
            host_check,
            joiner_check,
        }
    }

    #[tokio::test]
    async fn an_honest_join_over_tls_ends_with_one_key_and_one_check() {
        let gate = Arc::new(CodeGate::with_code(Code::parse("2468-1357").unwrap(), MADE));
        let out = join_once(gate.clone(), "24681357", true).await;
        let host = out.host.unwrap();
        let joiner = out.joiner.unwrap();
        assert_eq!(host.as_bytes(), joiner.as_bytes());
        assert!(out.host_check.is_some());
        assert_eq!(
            out.host_check, out.joiner_check,
            "both screens show one check"
        );
        assert_eq!(gate.tries_used(), 1);
    }

    #[tokio::test]
    async fn a_wrong_code_ends_the_join_on_both_sides_and_counts_one_try() {
        let gate = Arc::new(CodeGate::with_code(Code::parse("2468-1357").unwrap(), MADE));
        let out = join_once(gate.clone(), "2468-1358", true).await;
        assert_eq!(
            out.joiner.err(),
            Some(LinkError::Join(
                rikuri_control::join::JoinError::WrongCode { tries_left: 4 }
            ))
        );
        assert_eq!(out.host.err(), Some(LinkError::Refused));
        assert_eq!(gate.tries_used(), 1);
    }

    /// The owner says the checks differ: the host sends no proof, so the new
    /// node counts no try and a relay learns nothing of the code.
    #[tokio::test]
    async fn a_check_the_owner_does_not_confirm_sends_no_proof() {
        let gate = Arc::new(CodeGate::with_code(Code::parse("2468-1357").unwrap(), MADE));
        let out = join_once(gate.clone(), "24681357", false).await;
        assert_eq!(out.host.err(), Some(LinkError::NotConfirmed));
        assert_eq!(out.joiner.err(), Some(LinkError::Closed));
        assert!(out.joiner_check.is_some());
        assert_eq!(gate.tries_used(), 0);
    }

    /// A peer that sends a step out of order, an oversized frame or garbage is
    /// refused, with nothing counted.
    #[tokio::test]
    async fn the_new_node_refuses_steps_out_of_order_and_oversized_frames() {
        let gate = Arc::new(CodeGate::with_code(Code::parse("2468-1357").unwrap(), MADE));
        let proof_first = join_wire::encode(&Step::HostProof(rikuri_control::join::Proof(
            [0; rikuri_control::join::PROOF_LEN],
        )));
        // A frame of exactly the cap is read (here: refused as out of order).
        let mut at_cap = vec![b' '; join_wire::MAX_BYTES];
        at_cap[..proof_first.len()].copy_from_slice(&proof_first);
        for (frame, expected) in [
            (framed(&proof_first), LinkError::Unexpected),
            (framed(&at_cap), LinkError::Unexpected),
            (
                framed(b"not json"),
                LinkError::Wire(join_wire::WireError::Malformed),
            ),
            (
                (u16::try_from(join_wire::MAX_BYTES + 1).unwrap())
                    .to_be_bytes()
                    .to_vec(),
                LinkError::Wire(join_wire::WireError::TooLarge),
            ),
            (vec![0u8], LinkError::Closed),
        ] {
            let (mut a, mut b) = tokio::io::duplex(8192);
            a.write_all(&frame).await.unwrap();
            drop(a);
            let result = join_link::joiner(&mut b, [0; 48], &gate, || MADE, |_| {}).await;
            assert_eq!(result.err(), Some(expected));
        }
        assert_eq!(gate.tries_used(), 0);
    }

    #[tokio::test]
    async fn the_host_refuses_a_peer_that_answers_out_of_order() {
        let (mut a, mut b) = tokio::io::duplex(8192);
        let peer = tokio::spawn(async move {
            // Read the commit, then answer with a proof instead of an offer.
            let mut len = [0u8; 2];
            b.read_exact(&mut len).await.unwrap();
            let mut body = vec![0u8; usize::from(u16::from_be_bytes(len))];
            b.read_exact(&mut body).await.unwrap();
            let proof = join_wire::encode(&Step::JoinerProof(rikuri_control::join::Proof(
                [0; rikuri_control::join::PROOF_LEN],
            )));
            b.write_all(&framed(&proof)).await.unwrap();
        });
        let code = Code::parse("24681357").unwrap();
        let result = join_link::host(&mut a, [0; 48], &code, |_| async { true }).await;
        assert_eq!(result.err(), Some(LinkError::Unexpected));
        peer.await.unwrap();
    }

    fn framed(body: &[u8]) -> Vec<u8> {
        let mut out = u16::try_from(body.len()).unwrap().to_be_bytes().to_vec();
        out.extend_from_slice(body);
        out
    }

    async fn read_step(stream: &mut tokio::io::DuplexStream) -> Step {
        let mut len = [0u8; 2];
        stream.read_exact(&mut len).await.unwrap();
        let mut body = vec![0u8; usize::from(u16::from_be_bytes(len))];
        stream.read_exact(&mut body).await.unwrap();
        join_wire::decode(&body).unwrap()
    }

    /// A peer that runs the exchange, takes the host's proof and answers with
    /// another step: out of order, not a refusal.
    #[tokio::test]
    async fn the_host_refuses_a_step_other_than_the_joiners_proof_after_its_own() {
        let (mut a, mut b) = tokio::io::duplex(8192);
        let peer = tokio::spawn(async move {
            let Step::Commit(commit) = read_step(&mut b).await else {
                panic!("no commit")
            };
            let (start, offer) = rikuri_control::join::joiner_start(&[0; 48], &commit).unwrap();
            b.write_all(&framed(&join_wire::encode(&Step::Offer(offer))))
                .await
                .unwrap();
            let Step::Reveal(reveal) = read_step(&mut b).await else {
                panic!("no reveal")
            };
            start.reveal(&reveal).unwrap();
            let Step::HostProof(_) = read_step(&mut b).await else {
                panic!("no proof")
            };
            let again = join_wire::encode(&Step::HostProof(rikuri_control::join::Proof(
                [0; rikuri_control::join::PROOF_LEN],
            )));
            b.write_all(&framed(&again)).await.unwrap();
        });
        let code = Code::parse("24681357").unwrap();
        let result = join_link::host(&mut a, [0; 48], &code, |_| async { true }).await;
        assert_eq!(result.err(), Some(LinkError::Unexpected));
        peer.await.unwrap();
    }

    /// The waits, as literals: ten seconds per step, five minutes for the
    /// owner to compare the check.
    #[test]
    fn the_waits_are_ten_seconds_per_step_and_five_minutes_to_confirm() {
        assert_eq!(join_link::STEP_TIMEOUT, std::time::Duration::from_secs(10));
        assert_eq!(
            join_link::CONFIRM_TIMEOUT,
            std::time::Duration::from_secs(300)
        );
    }

    /// Every refusal has words the page or the screen shows.
    #[test]
    fn every_link_error_says_what_happened() {
        for (error, text) in [
            (LinkError::Io, "the connection to the other node failed"),
            (LinkError::Closed, "the other node closed the connection"),
            (LinkError::Timeout, "the other node did not answer in time"),
            (
                LinkError::Wire(join_wire::WireError::Malformed),
                "the join message is malformed",
            ),
            (
                LinkError::Unexpected,
                "the other node sent a step out of order",
            ),
            (
                LinkError::Join(rikuri_control::join::JoinError::CodeUsed),
                "this code has already been used",
            ),
            (
                LinkError::NotConfirmed,
                "the check was not confirmed: the join was stopped",
            ),
            (
                LinkError::Refused,
                "the new node refused the code: its screen says why (a wrong, used or \
                 expired code, or no tries left)",
            ),
        ] {
            assert_eq!(error.to_string(), text);
        }
    }
}
