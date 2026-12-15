// The `rikuri.local` responder's packet code (household HTTPS plan P8,
// option B): the parser's refusals, the packets it sends, and what each
// received packet means. Packets are built here byte by byte, independently
// of the module's own encoder, and three sent packets are pinned as literal
// bytes.
// Record: docs/build-records/2026-12-13-household-t4b-election.md

// The tests sit in a `#[cfg(test)]` module so that clippy.toml's
// `allow-unwrap-in-tests` covers their helpers too, with no `#[allow]` (the
// debt ratchet counts those).
#[cfg(test)]
mod tests {
    use std::net::Ipv4Addr;

    use rikuri_control::mdns::{
        self, GROUP, Heard, LEGACY_TTL, MAX_PACKET, MdnsError, NAME, PORT, Reply, TTL, announce,
        hear, parse, probe,
    };

    const OWN: Ipv4Addr = Ipv4Addr::new(192, 168, 1, 5);
    const QUERY: u16 = 0x0000;
    const RESPONSE: u16 = 0x8400;

    fn name(s: &str) -> Vec<u8> {
        let mut out = Vec::new();
        for label in s.split('.').filter(|l| !l.is_empty()) {
            out.push(u8::try_from(label.len()).unwrap());
            out.extend_from_slice(label.as_bytes());
        }
        out.push(0);
        out
    }

    fn question(n: &str, qtype: u16, class: u16) -> Vec<u8> {
        let mut out = name(n);
        out.extend_from_slice(&qtype.to_be_bytes());
        out.extend_from_slice(&class.to_be_bytes());
        out
    }

    fn record(n: &str, rtype: u16, class: u16, ttl: u32, data: &[u8]) -> Vec<u8> {
        let mut out = name(n);
        out.extend_from_slice(&rtype.to_be_bytes());
        out.extend_from_slice(&class.to_be_bytes());
        out.extend_from_slice(&ttl.to_be_bytes());
        out.extend_from_slice(&u16::try_from(data.len()).unwrap().to_be_bytes());
        out.extend_from_slice(data);
        out
    }

    fn packet(
        id: u16,
        flags: u16,
        qs: &[Vec<u8>],
        an: &[Vec<u8>],
        ns: &[Vec<u8>],
        ar: &[Vec<u8>],
    ) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(&id.to_be_bytes());
        out.extend_from_slice(&flags.to_be_bytes());
        for n in [qs.len(), an.len(), ns.len(), ar.len()] {
            out.extend_from_slice(&u16::try_from(n).unwrap().to_be_bytes());
        }
        for part in qs.iter().chain(an).chain(ns).chain(ar) {
            out.extend_from_slice(part);
        }
        out
    }

    fn a(n: &str, ttl: u32, addr: Ipv4Addr) -> Vec<u8> {
        record(n, 1, 1, ttl, &addr.octets())
    }

    fn heard(bytes: &[u8], from_port: u16, probing: bool) -> Heard {
        hear(&parse(bytes).unwrap(), from_port, OWN, probing)
    }

    fn query_for(n: &str, qtype: u16) -> Vec<u8> {
        packet(0, QUERY, &[question(n, qtype, 1)], &[], &[], &[])
    }

    // ---- constants -------------------------------------------------------------

    #[test]
    fn the_constants_are_rfc_6762s() {
        assert_eq!(NAME, "rikuri.local");
        assert_eq!(PORT, 5353);
        assert_eq!(GROUP, Ipv4Addr::new(224, 0, 0, 251));
        assert_eq!(MAX_PACKET, 9000);
        assert_eq!(TTL, 120);
        assert_eq!(LEGACY_TTL, 10);
    }

    // ---- the parser ------------------------------------------------------------

    #[test]
    fn a_query_is_read_with_its_unicast_bit() {
        let bytes = packet(
            7,
            QUERY,
            &[question("Rikuri.LOCAL", 1, 0x8001)],
            &[],
            &[],
            &[],
        );
        let p = parse(&bytes).unwrap();
        assert_eq!(p.id, 7);
        assert!(!p.response);
        assert_eq!((p.opcode, p.rcode), (0, 0));
        assert_eq!(p.questions.len(), 1);
        let q = &p.questions[0];
        assert_eq!(q.name.0, vec![b"Rikuri".to_vec(), b"LOCAL".to_vec()]);
        assert_eq!((q.qtype, q.class, q.unicast), (1, 1, true));
        assert!(q.name.is_household());
    }

    #[test]
    fn a_response_is_read_with_its_flush_bit_ttl_and_data() {
        let bytes = packet(
            0,
            RESPONSE,
            &[],
            &[record("rikuri.local", 1, 0x8001, 120, &[10, 0, 0, 9])],
            &[],
            &[record("x.local", 16, 1, 4500, b"\x03abc")],
        );
        let p = parse(&bytes).unwrap();
        assert!(p.response);
        let r = &p.answers[0];
        assert_eq!((r.rtype, r.class, r.flush, r.ttl), (1, 1, true, 120));
        assert_eq!(r.data, vec![10, 0, 0, 9]);
        assert_eq!(p.additional[0].data, b"\x03abc".to_vec());
        assert_eq!(p.additional[0].ttl, 4500);
        assert!(!p.additional[0].flush);
        assert!(p.authority.is_empty());
    }

    #[test]
    fn the_opcode_and_rcode_are_read() {
        let p = parse(&packet(0, 0x2803, &[], &[], &[], &[])).unwrap();
        assert_eq!((p.opcode, p.rcode), (5, 3));
    }

    #[test]
    fn a_compressed_name_is_followed_backwards() {
        // The answer's name is a pointer to the question's name at offset 12.
        let mut bytes = packet(
            0,
            RESPONSE,
            &[question("rikuri.local", 1, 1)],
            &[],
            &[],
            &[],
        );
        bytes[7] = 1; // one answer
        bytes.extend_from_slice(&[0xC0, 12, 0, 1, 0, 1, 0, 0, 0, 120, 0, 4, 10, 0, 0, 9]);
        let p = parse(&bytes).unwrap();
        assert!(p.answers[0].name.is_household());
        assert_eq!(p.answers[0].data, vec![10, 0, 0, 9]);
        // A label followed by a pointer: "x" then "rikuri.local".
        let mut bytes = packet(
            0,
            RESPONSE,
            &[question("rikuri.local", 1, 1)],
            &[],
            &[],
            &[],
        );
        bytes[7] = 1;
        bytes.extend_from_slice(&[
            1, b'x', 0xC0, 12, 0, 1, 0, 1, 0, 0, 0, 120, 0, 4, 10, 0, 0, 9,
        ]);
        let p = parse(&bytes).unwrap();
        assert_eq!(p.answers[0].name.0.len(), 3);
        assert!(!p.answers[0].name.is_household());
    }

    #[test]
    fn a_pointer_to_itself_or_forwards_is_refused() {
        // The question's name is a pointer to itself.
        let mut bytes = packet(0, QUERY, &[], &[], &[], &[]);
        bytes[5] = 1;
        bytes.extend_from_slice(&[0xC0, 12, 0, 1, 0, 1]);
        assert_eq!(parse(&bytes), Err(MdnsError::BadName));
        // A pointer forwards, to a valid name after it.
        let mut bytes = packet(0, QUERY, &[], &[], &[], &[]);
        bytes[5] = 1;
        bytes.extend_from_slice(&[0xC0, 18, 0, 1, 0, 1]);
        bytes.extend_from_slice(&name("rikuri.local"));
        assert_eq!(parse(&bytes), Err(MdnsError::BadName));
        // Two pointers to each other, the second one backwards.
        let mut bytes = packet(0, QUERY, &[], &[], &[], &[]);
        bytes[5] = 2;
        bytes.extend_from_slice(&[0xC0, 18, 0, 1, 0, 1, 0xC0, 12, 0, 1, 0, 1]);
        assert_eq!(parse(&bytes), Err(MdnsError::BadName));
    }

    #[test]
    fn a_pointer_above_255_uses_its_high_bits() {
        // Verifier r1 I1 at d976f295c (owner 2026-12-14): a pointer's offset is
        // 14 bits, its high six in the first byte. Question 1 is a 255-byte
        // name (offset 12 to 271), question 2 "rikuri.local" at 271 (0x10F),
        // question 3 a pointer to 271: it must resolve there, not to 0x0F.
        let long = "a".repeat(63);
        let mut bytes = packet(0, QUERY, &[], &[], &[], &[]);
        bytes[5] = 3;
        bytes.extend_from_slice(&question(
            &format!("{long}.{long}.{long}.{}", "a".repeat(61)),
            1,
            1,
        ));
        let second = bytes.len();
        assert_eq!(second, 0x10F);
        bytes.extend_from_slice(&question("rikuri.local", 1, 1));
        bytes.extend_from_slice(&[0xC1, 0x0F, 0, 1, 0, 1]);
        let p = parse(&bytes).unwrap();
        assert!(!p.questions[0].name.is_household());
        assert!(p.questions[2].name.is_household());
        assert_eq!(p.questions[2].name, p.questions[1].name);
    }

    #[test]
    fn a_pointer_redirected_by_dropping_its_high_bits_is_refused() {
        // Verifier r1 I1, second half: a pointer whose high bits make it
        // point forwards (0x10C = 268, past the pointer at 30) is refused,
        // although its low byte alone (12) would land on a valid
        // "rikuri.local" behind it.
        let mut bytes = packet(0, QUERY, &[], &[], &[], &[]);
        bytes[5] = 2;
        bytes.extend_from_slice(&question("rikuri.local", 1, 1));
        assert_eq!(bytes.len(), 30);
        bytes.extend_from_slice(&[0xC1, 12, 0, 1, 0, 1]);
        assert_eq!(parse(&bytes), Err(MdnsError::BadName));
    }

    #[test]
    fn reserved_label_types_are_refused() {
        for first in [0x40u8, 0x80] {
            let mut bytes = packet(0, QUERY, &[], &[], &[], &[]);
            bytes[5] = 1;
            bytes.extend_from_slice(&[first, 0, 0, 1, 0, 1]);
            assert_eq!(parse(&bytes), Err(MdnsError::BadName), "{first:#x}");
        }
    }

    #[test]
    fn a_label_over_63_or_a_name_over_255_bytes_is_refused() {
        let long = "a".repeat(63);
        assert!(parse(&query_for(&format!("{long}.local"), 1)).is_ok());
        let too_long = "a".repeat(64);
        assert_eq!(
            parse(&query_for(&format!("{too_long}.local"), 1)),
            Err(MdnsError::BadName)
        );
        // 4 labels of 63: 4 * 64 + 1 = 257 bytes on the wire, over 255.
        let name4 = [long.as_str(); 4].join(".");
        assert_eq!(parse(&query_for(&name4, 1)), Err(MdnsError::BadName));
        // 3 labels of 63 and one of 61: 3 * 64 + 62 + 1 = 255 bytes, allowed.
        let name255 = format!("{long}.{long}.{long}.{}", "a".repeat(61));
        assert!(parse(&query_for(&name255, 1)).is_ok());
        let name256 = format!("{long}.{long}.{long}.{}", "a".repeat(62));
        assert_eq!(parse(&query_for(&name256, 1)), Err(MdnsError::BadName));
    }

    #[test]
    fn a_name_built_of_pointers_over_255_bytes_is_refused() {
        // Five names, each a 60-byte label then a pointer to the one before it:
        // every pointer goes backwards, yet the fifth spells 5 * 61 + 1 bytes.
        let mut bytes = packet(0, QUERY, &[], &[], &[], &[]);
        bytes[5] = 5;
        let mut prev: Option<usize> = None;
        for _ in 0..5 {
            let at = bytes.len();
            bytes.push(60);
            bytes.extend_from_slice(&[b'a'; 60]);
            match prev {
                None => bytes.push(0),
                Some(p) => bytes.extend_from_slice(&[
                    0xC0 | u8::try_from(p >> 8).unwrap(),
                    u8::try_from(p & 0xff).unwrap(),
                ]),
            }
            bytes.extend_from_slice(&[0, 1, 0, 1]);
            prev = Some(at);
        }
        assert_eq!(parse(&bytes), Err(MdnsError::BadName));
    }

    #[test]
    fn truncated_packets_are_refused() {
        let whole = packet(
            0,
            RESPONSE,
            &[question("rikuri.local", 1, 1)],
            &[a("rikuri.local", 120, OWN)],
            &[],
            &[],
        );
        assert!(parse(&whole).is_ok());
        for len in 0..whole.len() {
            assert_eq!(
                parse(&whole[..len]),
                Err(MdnsError::Truncated),
                "cut at {len}"
            );
        }
    }

    #[test]
    fn a_count_larger_than_the_packet_is_refused() {
        for at in [4usize, 6, 8, 10] {
            let mut bytes = packet(0, QUERY, &[], &[], &[], &[]);
            bytes[at] = 0xff;
            bytes[at + 1] = 0xff;
            assert_eq!(parse(&bytes), Err(MdnsError::Truncated), "count at {at}");
        }
    }

    #[test]
    fn a_packet_over_9000_bytes_is_refused_unread() {
        let mut bytes = packet(0, QUERY, &[], &[], &[], &[]);
        bytes.resize(MAX_PACKET, 0);
        assert!(parse(&bytes).is_ok());
        bytes.push(0);
        assert_eq!(parse(&bytes), Err(MdnsError::TooLong));
    }

    #[test]
    fn the_household_name_is_matched_whole_and_without_case() {
        let is = |n: &str| {
            parse(&query_for(n, 1)).unwrap().questions[0]
                .name
                .is_household()
        };
        assert!(is("rikuri.local"));
        assert!(is("RIKURI.Local"));
        assert!(!is("rikuri"));
        assert!(!is("local"));
        assert!(!is("xrikuri.local"));
        assert!(!is("rikuri.localx"));
        assert!(!is("rikuri.local.x"));
        assert!(!is("x.rikuri.local"));
        assert!(!is("rikuri02.local"));
    }

    // ---- what the responder sends ----------------------------------------------

    #[test]
    fn the_announcement_is_these_bytes() {
        let mut want = vec![0, 0, 0x84, 0, 0, 0, 0, 1, 0, 0, 0, 0];
        want.extend_from_slice(b"\x06rikuri\x05local\x00");
        want.extend_from_slice(&[0, 1, 0x80, 1, 0, 0, 0, 120, 0, 4, 192, 168, 1, 5]);
        assert_eq!(announce(OWN, TTL), want);
        // The goodbye: the same with TTL 0.
        let goodbye = announce(OWN, 0);
        assert_eq!(&goodbye[..want.len() - 10], &want[..want.len() - 10]);
        assert_eq!(&goodbye[want.len() - 10..want.len() - 6], &[0, 0, 0, 0]);
    }

    #[test]
    fn the_probe_is_these_bytes() {
        let mut want = vec![0, 0, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0];
        want.extend_from_slice(b"\x06rikuri\x05local\x00");
        // Class IN without the unicast-response bit: the responder's socket,
        // bound to the group's address, never receives unicast, so a
        // defender must answer the probe to the group (record, part (b)).
        want.extend_from_slice(&[0, 255, 0, 1]);
        want.extend_from_slice(&[0xC0, 12, 0, 1, 0, 1, 0, 0, 0, 120, 0, 4, 192, 168, 1, 5]);
        assert_eq!(probe(OWN), want);
        let p = parse(&probe(OWN)).unwrap();
        assert!(p.questions[0].name.is_household());
        assert!(!p.questions[0].unicast);
        assert!(p.authority[0].name.is_household());
    }

    // ---- what a received packet means ------------------------------------------

    #[test]
    fn a_query_for_the_name_is_answered_to_the_group() {
        for qtype in [1, 255] {
            assert_eq!(
                heard(&query_for("rikuri.local", qtype), PORT, false),
                Heard::Answer(Reply::Multicast(announce(OWN, TTL)))
            );
        }
        // Asked among other questions, and with the unicast bit: still to the group.
        let bytes = packet(
            0,
            QUERY,
            &[
                question("other.local", 1, 1),
                question("RIKURI.local", 1, 0x8001),
            ],
            &[],
            &[],
            &[],
        );
        assert_eq!(
            heard(&bytes, PORT, false),
            Heard::Answer(Reply::Multicast(announce(OWN, TTL)))
        );
    }

    #[test]
    fn other_questions_get_nothing() {
        assert_eq!(
            heard(&query_for("rikuri.local", 28), PORT, false),
            Heard::Nothing
        );
        assert_eq!(
            heard(&query_for("rikuri.local", 16), PORT, false),
            Heard::Nothing
        );
        assert_eq!(
            heard(&query_for("other.local", 1), PORT, false),
            Heard::Nothing
        );
        assert_eq!(
            heard(
                &packet(0, QUERY, &[question("rikuri.local", 1, 3)], &[], &[], &[]),
                PORT,
                false
            ),
            Heard::Nothing
        );
        assert_eq!(
            heard(&packet(0, QUERY, &[], &[], &[], &[]), PORT, false),
            Heard::Nothing
        );
    }

    #[test]
    fn nothing_is_answered_while_probing() {
        assert_eq!(
            heard(&query_for("rikuri.local", 1), PORT, true),
            Heard::Nothing
        );
    }

    #[test]
    fn another_opcode_or_an_rcode_is_ignored() {
        // RFC 6762 §18.3 and §18.11: silently ignored, queries and responses alike.
        for flags in [0x0800u16, 0x0001] {
            let q = packet(0, flags, &[question("rikuri.local", 1, 1)], &[], &[], &[]);
            assert_eq!(heard(&q, PORT, false), Heard::Nothing, "{flags:#x}");
            let r = packet(
                0,
                RESPONSE | flags,
                &[],
                &[a("rikuri.local", 120, Ipv4Addr::new(10, 0, 0, 9))],
                &[],
                &[],
            );
            assert_eq!(heard(&r, PORT, false), Heard::Nothing, "{flags:#x}");
        }
    }

    #[test]
    fn a_known_answer_of_at_least_half_our_ttl_suppresses_ours() {
        // RFC 6762 §7.1.
        let with = |ttl: u32| {
            packet(
                0,
                QUERY,
                &[question("rikuri.local", 1, 1)],
                &[a("rikuri.local", ttl, OWN)],
                &[],
                &[],
            )
        };
        assert_eq!(heard(&with(120), PORT, false), Heard::Nothing);
        assert_eq!(heard(&with(60), PORT, false), Heard::Nothing);
        assert_eq!(
            heard(&with(59), PORT, false),
            Heard::Answer(Reply::Multicast(announce(OWN, TTL)))
        );
        // A known answer with another address does not suppress ours.
        let other = packet(
            0,
            QUERY,
            &[question("rikuri.local", 1, 1)],
            &[a("rikuri.local", 120, Ipv4Addr::new(10, 0, 0, 9))],
            &[],
            &[],
        );
        assert_eq!(
            heard(&other, PORT, false),
            Heard::Answer(Reply::Multicast(announce(OWN, TTL)))
        );
    }

    #[test]
    fn a_legacy_query_gets_a_unicast_answer_with_its_id_and_question() {
        // RFC 6762 §6.7: from a port other than 5353.
        let bytes = packet(
            0x1234,
            QUERY,
            &[question("Rikuri.Local", 1, 1)],
            &[],
            &[],
            &[],
        );
        let Heard::Answer(Reply::Unicast(reply)) = heard(&bytes, 40000, false) else {
            panic!("no unicast answer");
        };
        let p = parse(&reply).unwrap();
        assert_eq!(p.id, 0x1234);
        assert!(p.response);
        assert_eq!(p.questions.len(), 1);
        assert_eq!(
            p.questions[0].name.0,
            vec![b"Rikuri".to_vec(), b"Local".to_vec()]
        );
        assert_eq!((p.questions[0].qtype, p.questions[0].class), (1, 1));
        assert_eq!(p.answers.len(), 1);
        let r = &p.answers[0];
        assert!(r.name.is_household());
        assert_eq!(
            (r.rtype, r.class, r.flush, r.ttl),
            (1, 1, false, LEGACY_TTL)
        );
        assert_eq!(r.data, OWN.octets().to_vec());
        let mut want = vec![0x12, 0x34, 0x84, 0, 0, 1, 0, 1, 0, 0, 0, 0];
        want.extend_from_slice(b"\x06Rikuri\x05Local\x00\x00\x01\x00\x01");
        want.extend_from_slice(&[0xC0, 12, 0, 1, 0, 1, 0, 0, 0, 10, 0, 4, 192, 168, 1, 5]);
        assert_eq!(reply, want);
        // Port 5353 itself is not legacy.
        assert!(matches!(
            heard(&bytes, PORT, false),
            Heard::Answer(Reply::Multicast(_))
        ));
    }

    #[test]
    fn another_address_for_the_name_is_a_conflict_whether_probing_or_not() {
        let other = Ipv4Addr::new(10, 0, 0, 9);
        for probing in [true, false] {
            let an = packet(0, RESPONSE, &[], &[a("rikuri.local", 120, other)], &[], &[]);
            assert_eq!(heard(&an, PORT, probing), Heard::Conflict);
            let ar = packet(
                0,
                RESPONSE,
                &[],
                &[a("x.local", 120, other)],
                &[],
                &[a("RIKURI.local", 120, other)],
            );
            assert_eq!(heard(&ar, PORT, probing), Heard::Conflict);
            let ns = packet(0, RESPONSE, &[], &[], &[a("rikuri.local", 120, other)], &[]);
            assert_eq!(heard(&ns, PORT, probing), Heard::Conflict);
            // Any other type for the name is someone else's, too: we send only A.
            let aaaa = packet(
                0,
                RESPONSE,
                &[],
                &[record(
                    "rikuri.local",
                    28,
                    0x8001,
                    120,
                    &[0xfe, 0x80, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1],
                )],
                &[],
                &[],
            );
            assert_eq!(heard(&aaaa, PORT, probing), Heard::Conflict);
            // An A record of the wrong length is not ours either.
            let short = packet(
                0,
                RESPONSE,
                &[],
                &[record("rikuri.local", 1, 1, 120, &[192, 168, 1])],
                &[],
                &[],
            );
            assert_eq!(heard(&short, PORT, probing), Heard::Conflict);
        }
    }

    #[test]
    fn our_own_record_looped_back_another_name_or_a_goodbye_is_no_conflict() {
        for probing in [true, false] {
            assert_eq!(heard(&announce(OWN, TTL), PORT, probing), Heard::Nothing);
            assert_eq!(heard(&announce(OWN, 0), PORT, probing), Heard::Nothing);
            let name = packet(
                0,
                RESPONSE,
                &[],
                &[a("rikuri02.local", 120, Ipv4Addr::new(10, 0, 0, 9))],
                &[],
                &[],
            );
            assert_eq!(heard(&name, PORT, probing), Heard::Nothing);
            // Another holder leaving (TTL 0) frees the name; it does not contest it.
            let bye = packet(
                0,
                RESPONSE,
                &[],
                &[a("rikuri.local", 0, Ipv4Addr::new(10, 0, 0, 9))],
                &[],
                &[],
            );
            assert_eq!(heard(&bye, PORT, probing), Heard::Nothing);
        }
    }

    #[test]
    fn a_simultaneous_probe_is_a_tie_break_while_probing() {
        let probe_with = |records: &[Vec<u8>]| {
            packet(
                0,
                QUERY,
                &[question("rikuri.local", 255, 0x8001)],
                &[],
                records,
                &[],
            )
        };
        // A later address wins (RFC 6762 §8.2: bytes compared as unsigned).
        assert_eq!(
            heard(
                &probe_with(&[a("rikuri.local", 120, Ipv4Addr::new(192, 168, 1, 6))]),
                PORT,
                true
            ),
            Heard::LostTie
        );
        assert_eq!(
            heard(
                &probe_with(&[a("rikuri.local", 120, Ipv4Addr::new(200, 0, 0, 0))]),
                PORT,
                true
            ),
            Heard::LostTie
        );
        // An earlier one loses: we keep probing.
        assert_eq!(
            heard(
                &probe_with(&[a("rikuri.local", 120, Ipv4Addr::new(192, 168, 1, 4))]),
                PORT,
                true
            ),
            Heard::Nothing
        );
        assert_eq!(
            heard(
                &probe_with(&[a("rikuri.local", 120, Ipv4Addr::new(10, 255, 255, 255))]),
                PORT,
                true
            ),
            Heard::Nothing
        );
        // Our own probe looped back is a tie with ourselves: nothing.
        assert_eq!(heard(&probe(OWN), PORT, true), Heard::Nothing);
        // A larger type wins (AAAA is 28), whatever its data.
        let aaaa = record("rikuri.local", 28, 1, 120, &[0; 16]);
        assert_eq!(heard(&probe_with(&[aaaa]), PORT, true), Heard::LostTie);
        // A larger class wins.
        let chaos = record("rikuri.local", 1, 3, 120, &[0, 0, 0, 0]);
        assert_eq!(heard(&probe_with(&[chaos]), PORT, true), Heard::LostTie);
        // The class's top bit is not part of the comparison.
        let flushed = record("rikuri.local", 1, 0x8001, 120, &[192, 168, 1, 4]);
        assert_eq!(heard(&probe_with(&[flushed]), PORT, true), Heard::Nothing);
        // Our record plus one more that sorts after it: theirs is the longer set
        // after an equal first record, and wins. (Both sets are sorted first:
        // §8.2.)
        let more = probe_with(&[
            a("rikuri.local", 120, OWN),
            a("rikuri.local", 120, Ipv4Addr::new(192, 168, 1, 200)),
        ]);
        assert_eq!(heard(&more, PORT, true), Heard::LostTie);
        // One that sorts before ours decides on its own, and loses.
        let before = probe_with(&[
            a("rikuri.local", 120, OWN),
            a("rikuri.local", 120, Ipv4Addr::new(1, 1, 1, 1)),
        ]);
        assert_eq!(heard(&before, PORT, true), Heard::Nothing);
        // Records for other names in their authority section are not compared.
        let others = probe_with(&[a("x.local", 120, Ipv4Addr::new(255, 0, 0, 0))]);
        assert_eq!(heard(&others, PORT, true), Heard::Nothing);
    }

    #[test]
    fn once_published_a_rival_probe_is_answered_not_yielded_to() {
        let rival = packet(
            0,
            QUERY,
            &[question("rikuri.local", 255, 0x8001)],
            &[],
            &[a("rikuri.local", 120, Ipv4Addr::new(200, 0, 0, 0))],
            &[],
        );
        assert_eq!(
            heard(&rival, PORT, false),
            Heard::Answer(Reply::Multicast(announce(OWN, TTL)))
        );
    }

    #[test]
    fn the_module_names_rikuri_local() {
        assert_eq!(mdns::NAME, rikuri_control::tls::HOUSEHOLD_NAME);
    }

    #[test]
    fn our_address_under_another_type_or_class_is_still_a_conflict() {
        // Only an A record of class IN with our address is ours.
        for probing in [true, false] {
            let chaos = packet(
                0,
                RESPONSE,
                &[],
                &[record("rikuri.local", 1, 3, 120, &OWN.octets())],
                &[],
                &[],
            );
            assert_eq!(heard(&chaos, PORT, probing), Heard::Conflict);
            let txt = packet(
                0,
                RESPONSE,
                &[],
                &[record("rikuri.local", 16, 1, 120, &OWN.octets())],
                &[],
                &[],
            );
            assert_eq!(heard(&txt, PORT, probing), Heard::Conflict);
        }
    }

    #[test]
    fn after_a_chain_of_pointers_the_next_entry_is_read_where_the_name_ended() {
        // Question 1 spells "rikuri.local"; question 2 is "a" then a pointer to
        // question 1; question 3 is "b" then a pointer to question 2, whose own
        // pointer is followed too. Then one answer, read after question 3's
        // first pointer, not after the last one followed.
        let mut bytes = packet(0, RESPONSE, &[], &[], &[], &[]);
        bytes[5] = 3;
        bytes[7] = 1;
        bytes.extend_from_slice(&name("rikuri.local"));
        bytes.extend_from_slice(&[0, 1, 0, 1]);
        let second = bytes.len();
        bytes.extend_from_slice(&[1, b'a', 0xC0, 12, 0, 1, 0, 1]);
        bytes.extend_from_slice(&[1, b'b', 0xC0, u8::try_from(second).unwrap(), 0, 1, 0, 1]);
        bytes.extend_from_slice(&a("x.local", 77, Ipv4Addr::new(10, 1, 2, 3)));
        let p = parse(&bytes).unwrap();
        assert_eq!(p.questions[2].name.0.len(), 4);
        assert_eq!(p.answers[0].ttl, 77);
        assert_eq!(p.answers[0].data, vec![10, 1, 2, 3]);
    }
}
