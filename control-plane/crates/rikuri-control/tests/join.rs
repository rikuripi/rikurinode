//! The node join's protocol (household plan P4, D31; the owner's option 1 of
//! 2026-12-11): the exchange, the 6-digit check, the code proofs and the
//! joiner's try limit, each refusal tested.
//! Record: docs/build-records/2026-12-11-household-t3-join.md

// The tests sit in a `#[cfg(test)]` module so that clippy.toml's
// `allow-unwrap-in-tests` covers their helpers too, with no `#[allow]` (the
// debt ratchet counts those).
#[cfg(test)]
mod tests {
    use std::sync::{Arc, Barrier};

    use rikuri_control::join::{
        self, Code, CodeGate, HostConfirmed, JoinError, JoinerKeyed, Offer, Reveal,
    };

    const CHANNEL: &[u8] = b"tls-exporter-of-this-connection";
    const MADE: u64 = 1_800_000_000;

    fn code(text: &str) -> Code {
        Code::parse(text).unwrap()
    }

    /// An honest exchange up to the point where both sides show the check.
    fn keyed(host_channel: &[u8], joiner_channel: &[u8]) -> (HostConfirmed, JoinerKeyed, u32, u32) {
        let (host, commit) = join::host_start(host_channel).unwrap();
        let (joiner, offer) = join::joiner_start(joiner_channel, &commit).unwrap();
        let (host, reveal) = host.offer(&offer).unwrap();
        let joiner = joiner.reveal(&reveal).unwrap();
        let host_check = host.check().to_string().parse().unwrap();
        let joiner_check = joiner.check().to_string().parse().unwrap();
        (host.confirm(), joiner, host_check, joiner_check)
    }

    #[test]
    fn an_honest_join_shows_the_same_check_and_ends_with_the_same_key() {
        let right = code("4711-0815");
        let gate = CodeGate::with_code(right.clone(), MADE);
        let (host, joiner, host_check, joiner_check) = keyed(CHANNEL, CHANNEL);
        assert_eq!(host_check, joiner_check);
        let shown = host_check.to_string();
        assert!(shown.len() <= 6);
        let host_proof = host.prove(&right);
        let (joiner_proof, joiner_key) = joiner.answer(&gate, MADE + 1, &host_proof).unwrap();
        let host_key = host.finish(&right, &joiner_proof).unwrap();
        assert_eq!(host_key.as_bytes(), joiner_key.as_bytes());
        assert_eq!(gate.tries_used(), 1);
    }

    #[test]
    fn the_check_is_six_digits_with_leading_zeros() {
        for _ in 0..20 {
            six_digits_once();
        }
    }

    fn six_digits_once() {
        let (host, _joiner, _, _) = {
            let (host, commit) = join::host_start(CHANNEL).unwrap();
            let (joiner, offer) = join::joiner_start(CHANNEL, &commit).unwrap();
            let (host, reveal) = host.offer(&offer).unwrap();
            let joiner = joiner.reveal(&reveal).unwrap();
            (host, joiner, 0, 0)
        };
        let shown = host.check().to_string();
        assert_eq!(shown.len(), join::CHECK_DIGITS);
        assert_eq!(join::CHECK_DIGITS, 6);
        assert!(shown.bytes().all(|b| b.is_ascii_digit()));
    }

    #[test]
    fn every_exchange_has_its_own_check_and_key() {
        let right = code("12345678");
        let mut checks = Vec::new();
        let mut keys = Vec::new();
        for _ in 0..8 {
            let (host, joiner, check, _) = keyed(CHANNEL, CHANNEL);
            checks.push(check);
            let gate = CodeGate::with_code(right.clone(), MADE);
            let (_, key) = joiner.answer(&gate, MADE, &host.prove(&right)).unwrap();
            assert_ne!(key.as_bytes(), &[0u8; 32]);
            keys.push(*key.as_bytes());
        }
        keys.sort_unstable();
        keys.dedup();
        assert_eq!(keys.len(), 8, "every join has its own session key");
        checks.sort_unstable();
        checks.dedup();
        assert!(
            checks.len() > 1,
            "the check must come from the fresh exchange"
        );
    }

    /// A relay that runs the exchange with both sides, even one that knows the
    /// code, sees two different checks: one leg each.
    #[test]
    fn a_relay_with_its_own_keys_shows_different_checks_on_the_two_legs() {
        for _ in 0..5 {
            // The real host talks to the relay, which plays the joiner.
            let (host, host_commit) = join::host_start(CHANNEL).unwrap();
            let (relay_as_joiner, relay_offer) = join::joiner_start(CHANNEL, &host_commit).unwrap();
            let (host, host_reveal) = host.offer(&relay_offer).unwrap();
            let relay_as_joiner = relay_as_joiner.reveal(&host_reveal).unwrap();
            // The relay plays the host to the real joiner.
            let (relay_as_host, relay_commit) = join::host_start(CHANNEL).unwrap();
            let (joiner, joiner_offer) = join::joiner_start(CHANNEL, &relay_commit).unwrap();
            let (relay_as_host, relay_reveal) = relay_as_host.offer(&joiner_offer).unwrap();
            let joiner = joiner.reveal(&relay_reveal).unwrap();
            assert_eq!(host.check(), relay_as_joiner.check());
            assert_eq!(relay_as_host.check(), joiner.check());
            assert_ne!(host.check(), joiner.check(), "the owner sees two checks");
        }
    }

    #[test]
    fn a_reveal_that_does_not_match_the_commitment_is_refused() {
        let (_host, commit) = join::host_start(CHANNEL).unwrap();
        let (joiner, offer) = join::joiner_start(CHANNEL, &commit).unwrap();
        let (other_host, _) = join::host_start(CHANNEL).unwrap();
        let (_, other_reveal) = other_host.offer(&offer).unwrap();
        assert_eq!(
            joiner.reveal(&other_reveal).err(),
            Some(JoinError::CommitMismatch)
        );
    }

    #[test]
    fn a_reveal_with_a_changed_nonce_or_key_is_refused() {
        let (host, commit) = join::host_start(CHANNEL).unwrap();
        let (joiner, offer) = join::joiner_start(CHANNEL, &commit).unwrap();
        let (_host, reveal) = host.offer(&offer).unwrap();
        let mut nonce = reveal.clone();
        nonce.nonce[0] ^= 1;
        let (joiner2, _) = join::joiner_start(CHANNEL, &commit).unwrap();
        assert_eq!(
            joiner2.reveal(&nonce).err(),
            Some(JoinError::CommitMismatch)
        );
        let mut key = reveal.clone();
        key.public[96] ^= 1;
        assert_eq!(joiner.reveal(&key).err(), Some(JoinError::CommitMismatch));
    }

    #[test]
    fn an_offer_whose_key_is_not_a_p384_point_is_refused() {
        let (host, _) = join::host_start(CHANNEL).unwrap();
        let short = Offer {
            public: vec![4; join::PUBLIC_LEN - 1],
            nonce: [7; join::NONCE_LEN],
        };
        assert_eq!(host.offer(&short).err(), Some(JoinError::BadKey));
        let (host, _) = join::host_start(CHANNEL).unwrap();
        let mut off_curve = vec![0u8; join::PUBLIC_LEN];
        off_curve[0] = 4;
        off_curve[1] = 1;
        let off_curve = Offer {
            public: off_curve,
            nonce: [7; join::NONCE_LEN],
        };
        assert_eq!(host.offer(&off_curve).err(), Some(JoinError::KeyExchange));
    }

    #[test]
    fn a_reveal_whose_key_is_not_a_p384_point_is_refused() {
        let (_host, commit) = join::host_start(CHANNEL).unwrap();
        let (joiner, _) = join::joiner_start(CHANNEL, &commit).unwrap();
        let reveal = Reveal {
            public: vec![4; 3],
            nonce: [0; join::NONCE_LEN],
        };
        assert!(joiner.reveal(&reveal).is_err());
    }

    /// A changed offer nonce reaches the host only: the two transcripts differ,
    /// so the host's proof does not pass at the joiner.
    #[test]
    fn a_tampered_offer_makes_the_joiner_refuse_the_hosts_proof() {
        let right = code("12345678");
        let gate = CodeGate::with_code(right.clone(), MADE);
        let (host, commit) = join::host_start(CHANNEL).unwrap();
        let (joiner, offer) = join::joiner_start(CHANNEL, &commit).unwrap();
        let mut tampered = offer.clone();
        tampered.nonce[5] ^= 0x80;
        let (host, reveal) = host.offer(&tampered).unwrap();
        let joiner = joiner.reveal(&reveal).unwrap();
        let proof = host.confirm().prove(&right);
        assert_eq!(
            joiner.answer(&gate, MADE, &proof).err(),
            Some(JoinError::WrongCode { tries_left: 4 })
        );
    }

    /// Each side feeds in its own TLS connection's exporter value: a relay that
    /// ends TLS on both sides makes them differ.
    #[test]
    fn a_different_tls_channel_makes_the_proof_fail_and_the_checks_differ() {
        let right = code("12345678");
        let gate = CodeGate::with_code(right.clone(), MADE);
        let mut differ = false;
        for _ in 0..3 {
            let (host, joiner, host_check, joiner_check) = keyed(b"channel-a", b"channel-b");
            differ |= host_check != joiner_check;
            let proof = host.prove(&right);
            assert!(matches!(
                joiner.answer(&gate, MADE, &proof),
                Err(JoinError::WrongCode { .. })
            ));
        }
        assert!(differ);
    }

    #[test]
    fn a_wrong_code_is_refused_and_counted() {
        let gate = CodeGate::with_code(code("12345678"), MADE);
        let (host, joiner, _, _) = keyed(CHANNEL, CHANNEL);
        let proof = host.prove(&code("12345679"));
        assert_eq!(
            joiner.answer(&gate, MADE, &proof).err(),
            Some(JoinError::WrongCode { tries_left: 4 })
        );
        assert_eq!(gate.tries_used(), 1);
    }

    #[test]
    fn five_tries_in_all_then_even_the_right_code_is_refused() {
        let right = code("12345678");
        let gate = CodeGate::with_code(right.clone(), MADE);
        for left in [4, 3, 2, 1, 0] {
            let (host, joiner, _, _) = keyed(CHANNEL, CHANNEL);
            let proof = host.prove(&code("00000000"));
            assert_eq!(
                joiner.answer(&gate, MADE, &proof).err(),
                Some(JoinError::WrongCode { tries_left: left })
            );
        }
        let (host, joiner, _, _) = keyed(CHANNEL, CHANNEL);
        let proof = host.prove(&right);
        assert_eq!(
            joiner.answer(&gate, MADE, &proof).err(),
            Some(JoinError::NoTriesLeft)
        );
        assert_eq!(gate.tries_used(), 5);
        assert_eq!(join::MAX_TRIES, 5);
    }

    #[test]
    fn the_right_code_on_the_fifth_try_is_accepted() {
        let right = code("12345678");
        let gate = CodeGate::with_code(right.clone(), MADE);
        for _ in 0..4 {
            let (host, joiner, _, _) = keyed(CHANNEL, CHANNEL);
            let proof = host.prove(&code("87654321"));
            assert!(joiner.answer(&gate, MADE, &proof).is_err());
        }
        let (host, joiner, _, _) = keyed(CHANNEL, CHANNEL);
        let proof = host.prove(&right);
        let (joiner_proof, _) = joiner.answer(&gate, MADE, &proof).unwrap();
        host.finish(&right, &joiner_proof).unwrap();
    }

    #[test]
    fn a_code_is_used_once() {
        let right = code("12345678");
        let gate = CodeGate::with_code(right.clone(), MADE);
        let (host, joiner, _, _) = keyed(CHANNEL, CHANNEL);
        let proof = host.prove(&right);
        joiner.answer(&gate, MADE, &proof).unwrap();
        let (host, joiner, _, _) = keyed(CHANNEL, CHANNEL);
        let proof = host.prove(&right);
        assert_eq!(
            joiner.answer(&gate, MADE, &proof).err(),
            Some(JoinError::CodeUsed)
        );
    }

    #[test]
    fn a_code_lives_ten_minutes_and_not_before_it_was_made() {
        let right = code("12345678");
        assert_eq!(join::CODE_LIFETIME_SECS, 600);
        for (now, expected) in [
            (MADE + 600, Some(JoinError::CodeExpired)),
            (MADE + 6000, Some(JoinError::CodeExpired)),
            (MADE - 1, Some(JoinError::CodeExpired)),
            (MADE + 599, None),
        ] {
            let gate = CodeGate::with_code(right.clone(), MADE);
            let (host, joiner, _, _) = keyed(CHANNEL, CHANNEL);
            let proof = host.prove(&right);
            assert_eq!(
                joiner.answer(&gate, now, &proof).err(),
                expected,
                "now {now}"
            );
            let counted = u32::from(expected.is_none());
            assert_eq!(gate.tries_used(), counted, "an expired code counts no try");
        }
    }

    #[test]
    fn the_host_refuses_a_wrong_or_reflected_joiner_proof() {
        let right = code("12345678");
        // A joiner that proves another code: the host refuses its proof.
        let gate = CodeGate::with_code(right.clone(), MADE);
        let (host, joiner, _, _) = keyed(CHANNEL, CHANNEL);
        let host_proof = host.prove(&right);
        let (joiner_proof, _) = joiner.answer(&gate, MADE, &host_proof).unwrap();
        assert_eq!(
            host.finish(&code("12345670"), &joiner_proof).err(),
            Some(JoinError::ProofRefused)
        );
        // The host's own proof sent back as the joiner's.
        let (host, _joiner, _, _) = keyed(CHANNEL, CHANNEL);
        let reflected = host.prove(&right);
        assert_eq!(
            host.finish(&right, &reflected).err(),
            Some(JoinError::ProofRefused)
        );
        // A joiner proof from another exchange.
        let gate = CodeGate::with_code(right.clone(), MADE);
        let (host_a, joiner_a, _, _) = keyed(CHANNEL, CHANNEL);
        let (host_b, _joiner_b, _, _) = keyed(CHANNEL, CHANNEL);
        let (proof_a, _) = joiner_a.answer(&gate, MADE, &host_a.prove(&right)).unwrap();
        assert_eq!(
            host_b.finish(&right, &proof_a).err(),
            Some(JoinError::ProofRefused)
        );
    }

    #[test]
    fn concurrent_wrong_tries_count_five_and_no_more() {
        for _ in 0..25 {
            let right = code("12345678");
            let gate = Arc::new(CodeGate::with_code(right.clone(), MADE));
            let barrier = Arc::new(Barrier::new(10));
            let mut handles = Vec::new();
            for _ in 0..10 {
                let (gate, barrier) = (gate.clone(), barrier.clone());
                let (host, joiner, _, _) = keyed(CHANNEL, CHANNEL);
                let proof = host.prove(&code("00000001"));
                handles.push(std::thread::spawn(move || {
                    barrier.wait();
                    joiner.answer(&gate, MADE, &proof).err().unwrap()
                }));
            }
            let results: Vec<JoinError> = handles.into_iter().map(|h| h.join().unwrap()).collect();
            let wrong = results
                .iter()
                .filter(|e| matches!(e, JoinError::WrongCode { .. }))
                .count();
            let none_left = results
                .iter()
                .filter(|e| **e == JoinError::NoTriesLeft)
                .count();
            assert_eq!((wrong, none_left), (5, 5));
            assert_eq!(gate.tries_used(), 5);
            let (host, joiner, _, _) = keyed(CHANNEL, CHANNEL);
            let proof = host.prove(&right);
            assert_eq!(
                joiner.answer(&gate, MADE, &proof).err(),
                Some(JoinError::NoTriesLeft)
            );
        }
    }

    #[test]
    fn two_concurrent_right_tries_admit_exactly_one() {
        for _ in 0..25 {
            let right = code("12345678");
            let gate = Arc::new(CodeGate::with_code(right.clone(), MADE));
            let barrier = Arc::new(Barrier::new(2));
            let mut handles = Vec::new();
            for _ in 0..2 {
                let (gate, barrier) = (gate.clone(), barrier.clone());
                let (host, joiner, _, _) = keyed(CHANNEL, CHANNEL);
                let proof = host.prove(&right);
                handles.push(std::thread::spawn(move || {
                    barrier.wait();
                    joiner.answer(&gate, MADE, &proof).map(|_| ()).err()
                }));
            }
            let mut results: Vec<Option<JoinError>> =
                handles.into_iter().map(|h| h.join().unwrap()).collect();
            results.sort_by_key(|r| r.is_some());
            assert_eq!(results, vec![None, Some(JoinError::CodeUsed)]);
        }
    }

    #[test]
    fn a_new_code_is_eight_digits_shown_as_two_groups_of_four() {
        let mut seen = std::collections::BTreeSet::new();
        for _ in 0..50 {
            let made = Code::new().unwrap();
            let shown = made.display();
            assert_eq!(shown.len(), 9);
            assert_eq!(&shown[4..5], "-");
            assert!(
                shown
                    .bytes()
                    .filter(|b| *b != b'-')
                    .all(|b| b.is_ascii_digit())
            );
            assert_eq!(Code::parse(&shown), Some(made.clone()));
            seen.insert(shown);
        }
        assert!(seen.len() > 45, "codes must be random");
        assert_eq!(join::CODE_DIGITS, 8);
        let gate = CodeGate::new(MADE).unwrap();
        assert_eq!(gate.code().display().len(), 9);
        assert_eq!(gate.tries_used(), 0);
    }

    #[test]
    fn a_typed_code_is_read_with_or_without_its_separator() {
        let expected = code("12345678");
        assert_eq!(expected.display(), "1234-5678");
        for typed in ["12345678", "1234-5678", "1234 5678", " 1234-5678 "] {
            assert_eq!(Code::parse(typed), Some(expected.clone()), "{typed:?}");
        }
        for typed in [
            "",
            "1234567",
            "123456789",
            "1234-567a",
            "abcdefgh",
            "１２３４５６７８",
            "1234--5678",
            "12-345678",
            "1234\n5678",
        ] {
            assert_eq!(Code::parse(typed), None, "{typed:?}");
        }
    }

    #[test]
    fn a_code_and_a_session_key_are_never_printed() {
        let right = code("98765432");
        assert_eq!(format!("{right:?}"), "Code(..)");
        let gate = CodeGate::with_code(right.clone(), MADE);
        let (host, joiner, _, _) = keyed(CHANNEL, CHANNEL);
        let (_, key) = joiner.answer(&gate, MADE, &host.prove(&right)).unwrap();
        assert_eq!(format!("{key:?}"), "SessionKey(..)");
    }

    /// Every refusal of the protocol has words the page or the screen shows.
    #[test]
    fn every_join_error_says_what_happened() {
        for (error, text) in [
            (JoinError::Random, "the system's random source failed"),
            (
                JoinError::BadKey,
                "the other node sent a key of the wrong length",
            ),
            (
                JoinError::CommitMismatch,
                "the other node's key does not match what it committed to",
            ),
            (
                JoinError::KeyExchange,
                "the other node's key is not a P-384 point",
            ),
            (
                JoinError::WrongCode { tries_left: 3 },
                "the code is wrong; 3 tries left",
            ),
            (JoinError::CodeUsed, "this code has already been used"),
            (JoinError::CodeExpired, "this code has expired"),
            (JoinError::NoTriesLeft, "this code has had its five tries"),
            (
                JoinError::ProofRefused,
                "the new node did not prove the code",
            ),
        ] {
            assert_eq!(error.to_string(), text);
        }
    }
}
