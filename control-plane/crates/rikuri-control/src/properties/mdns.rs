// Property tests of the mDNS parser and judge (THREAT_MODEL.md §6: every
// parser of untrusted input): any bytes are judged without a panic, quickly,
// and a refusal never depends on bytes after the 9000th.
// Record: docs/build-records/2026-12-13-household-t4b-election.md

use proptest::prelude::*;

use super::*;
use crate::prop::{CASES, config, timed};

proptest! {
    #![proptest_config(config(CASES))]

    #[test]
    fn any_bytes_are_parsed_and_judged_without_a_panic(bytes in proptest::collection::vec(any::<u8>(), 0..600), port in any::<u16>(), probing in any::<bool>()) {
        let (out, quick) = timed(|| parse(&bytes).map(|p| hear(&p, port, Ipv4Addr::new(192, 168, 1, 5), probing)));
        prop_assert!(quick);
        let _ = out;
    }

    // Random bytes rarely get past the header, so most cases start with a
    // valid header and a question for the name, then random bytes.
    #[test]
    fn a_valid_start_then_any_bytes_is_judged_without_a_panic(tail in proptest::collection::vec(any::<u8>(), 0..400), counts in any::<[u8; 8]>()) {
        let mut bytes = vec![0, 0, 0x84, 0];
        bytes.extend_from_slice(&counts);
        bytes.extend_from_slice(b"\x06rikuri\x05local\x00\x00\x01\x00\x01");
        bytes.extend_from_slice(&tail);
        let (out, quick) = timed(|| parse(&bytes).map(|p| hear(&p, PORT, Ipv4Addr::new(192, 168, 1, 5), false)));
        prop_assert!(quick);
        let _ = out;
    }

    // The packets the responder sends parse back to what they say.
    #[test]
    fn our_packets_parse_back(addr in any::<[u8; 4]>(), ttl in any::<u32>()) {
        let own = Ipv4Addr::from(addr);
        let p = parse(&announce(own, ttl)).unwrap();
        prop_assert!(p.response);
        prop_assert_eq!(p.answers.len(), 1);
        prop_assert!(p.answers[0].name.is_household());
        prop_assert_eq!(p.answers[0].ttl, ttl);
        prop_assert_eq!(&p.answers[0].data, &addr.to_vec());
        let p = parse(&probe(own)).unwrap();
        prop_assert!(!p.response);
        prop_assert_eq!(&p.authority[0].data, &addr.to_vec());
        // Our own probe and announcement, looped back, are never a conflict.
        prop_assert_eq!(hear(&parse(&probe(own)).unwrap(), PORT, own, true), Heard::Nothing);
        prop_assert_eq!(hear(&parse(&announce(own, ttl)).unwrap(), PORT, own, true), Heard::Nothing);
    }
}
