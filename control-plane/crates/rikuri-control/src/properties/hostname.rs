// Property tests of the D-Bus message parser and the node's name (THREAT_MODEL.md
// §6, first targets: `parse_message`, hostname parsing). Seeded, a fixed case
// count, no file written (`crate::prop`).
// Record: docs/build-records/2026-12-07-proptest-first-targets.md

use proptest::prelude::*;

use super::*;
use crate::prop::{CASES, config, timed};

fn name() -> impl Strategy<Value = NodeName> {
    "[a-z0-9]([a-z0-9-]{0,61}[a-z0-9])?"
        .prop_filter("not localhost", |s| s != "localhost")
        .prop_map(|s| NodeName::parse(&s).expect("a name"))
}

// A header the parser reads past its first checks: little-endian, a known
// type, version 1, then arbitrary lengths, fields and body.
fn plausible() -> impl Strategy<Value = Vec<u8>> {
    (
        1u8..=4,
        any::<u8>(),
        prop::collection::vec(any::<u8>(), 12..600),
    )
        .prop_map(|(kind, flags, rest)| {
            let mut buf = vec![b'l', kind, flags, 1];
            buf.extend(rest);
            buf
        })
}

// A message with real header fields of every type the parser reads, with
// arbitrary codes, lengths and contents; a field's length may lie, pointing
// past the field or past the buffer.
fn with_fields() -> impl Strategy<Value = Vec<u8>> {
    (
        1u8..=4,
        prop::collection::vec(
            (
                any::<u8>(),
                prop::sample::select(b"usogxy".to_vec()),
                prop::collection::vec(any::<u8>(), 0..12),
                prop::option::weighted(0.3, prop_oneof![any::<u32>(), 0u32..64]),
            ),
            0..5,
        ),
        0u32..64,
    )
        .prop_map(|(kind, fields, body)| {
            let mut f = Vec::new();
            for (code, ty, value, lie) in fields {
                while f.len() % 8 != 0 {
                    f.push(0);
                }
                f.extend([code, 1, ty, 0]);
                f.extend(lie.unwrap_or(value.len() as u32).to_le_bytes());
                f.extend(&value);
                f.push(0);
            }
            let mut buf = vec![b'l', kind, 0, 1];
            buf.extend(body.to_le_bytes());
            buf.extend(7u32.to_le_bytes());
            buf.extend((f.len() as u32).to_le_bytes());
            buf.extend(f);
            while buf.len() % 8 != 0 {
                buf.push(0);
            }
            buf.extend(std::iter::repeat_n(0u8, body as usize));
            buf
        })
}

fn judged(buf: &[u8]) -> Result<(), TestCaseError> {
    let (out, quick) = timed(|| parse_message(buf));
    prop_assert!(quick, "one message took over the limit");
    match out {
        Ok(Some((_, used))) => {
            prop_assert!(used <= buf.len(), "took {} of {} bytes", used, buf.len());
            prop_assert!(used <= MAX_MESSAGE);
            prop_assert!(used >= 16);
        }
        Ok(None) => prop_assert!(buf.len() < MAX_MESSAGE, "incomplete beyond the limit"),
        Err(BusError::Protocol(_)) => {}
        Err(other) => prop_assert!(false, "not a protocol refusal: {:?}", other),
    }
    Ok(())
}

proptest! {
    #![proptest_config(config(CASES))]

    #[test]
    fn any_bytes_are_judged_without_a_panic(buf in prop::collection::vec(any::<u8>(), 0..600)) {
        judged(&buf)?;
    }

    #[test]
    fn any_plausible_header_is_judged_without_a_panic(buf in plausible()) {
        judged(&buf)?;
    }

    #[test]
    fn any_header_fields_are_judged_without_a_panic(buf in with_fields()) {
        judged(&buf)?;
        // Every prefix too: a message cut anywhere is incomplete or refused.
        for cut in 0..buf.len() {
            judged(&buf[..cut])?;
        }
    }

    // A string field must end in its NUL: the same field with any other byte
    // there is refused, never read.
    #[test]
    fn a_string_field_without_its_nul_is_refused(
        value in prop::collection::vec(1u8..=255, 0..12),
        end in any::<u8>(),
        serial in 1u32..,
    ) {
        let mut f = vec![1, 1, b'o', 0];
        f.extend((value.len() as u32).to_le_bytes());
        f.extend(&value);
        f.push(end);
        let mut buf = vec![b'l', 2, 0, 1];
        buf.extend(0u32.to_le_bytes());
        buf.extend(serial.to_le_bytes());
        buf.extend((f.len() as u32).to_le_bytes());
        buf.extend(f);
        while buf.len() % 8 != 0 {
            buf.push(0);
        }
        let out = parse_message(&buf);
        if end == 0 {
            let (message, used) = out.unwrap().expect("whole");
            prop_assert_eq!(used, buf.len());
            prop_assert_eq!(message.serial, serial);
        } else {
            prop_assert!(matches!(out, Err(BusError::Protocol(_))), "{:?}", out.map(|m| m.map(|(m, _)| m)));
        }
    }

    // A message whose header claims more than the limit is refused at once,
    // never waited for.
    #[test]
    fn a_message_over_the_limit_is_refused_at_once(
        kind in 1u8..=4,
        body in (MAX_MESSAGE as u32)..=u32::MAX,
        fields in 0u32..64,
    ) {
        let mut buf = vec![b'l', kind, 0, 1];
        buf.extend(body.to_le_bytes());
        buf.extend(1u32.to_le_bytes());
        buf.extend(fields.to_le_bytes());
        prop_assert!(matches!(parse_message(&buf), Err(BusError::Protocol(_))));
    }

    // Round trip: every call this client writes reads back whole, with its
    // serial; every shorter prefix is incomplete, never a message.
    #[test]
    fn the_calls_this_client_writes_read_back(n in name(), serial in 1u32..) {
        for call in [
            hello(serial),
            set_static_hostname_call(&n, serial),
            resolve_hostname_call(&n, serial),
        ] {
            let (message, used) = parse_message(&call).unwrap().expect("whole");
            prop_assert_eq!(used, call.len());
            prop_assert_eq!(message.kind, Kind::Call);
            prop_assert_eq!(message.serial, serial);
            prop_assert_eq!(message.reply_serial, None);
            for cut in 0..call.len() {
                prop_assert!(
                    parse_message(&call[..cut]).unwrap().is_none(),
                    "a prefix of {} read as whole",
                    cut
                );
            }
        }
    }

    // NodeName::parse against an independent statement of its rule.
    #[test]
    fn a_name_is_accepted_exactly_by_its_rule(raw in "[a-zA-Z0-9.\\- _]{0,70}|\\PC{0,8}|localhost|LocalHost") {
        let lower = raw.to_ascii_lowercase();
        let b = lower.as_bytes();
        let rule = (1..=63).contains(&b.len())
            && b[0] != b'-'
            && b[b.len() - 1] != b'-'
            && b
                .iter()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == b'-')
            && lower != "localhost";
        match NodeName::parse(&raw) {
            Ok(n) => {
                prop_assert!(rule, "{:?} accepted", raw);
                prop_assert_eq!(n.as_str(), lower.as_str());
                prop_assert_eq!(NodeName::parse(n.as_str()), Ok(n.clone()));
            }
            Err(NotAName) => prop_assert!(!rule, "{:?} refused", raw),
        }
    }

    #[test]
    fn a_name_round_trips_through_a_hostname_file(
        n in name(),
        before in prop::collection::vec("#[^\n]{0,20}|[ \t]{0,3}", 0..4),
    ) {
        let mut text = before.join("\n");
        text.push_str(&format!("\n  {}  \n", n.as_str()));
        prop_assert_eq!(name_in(&text), Some(n));
    }
}
