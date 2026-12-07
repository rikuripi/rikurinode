// Property tests of session cookies and records (THREAT_MODEL.md §6, first
// targets: `session::cookie_value`, `verify_record`).
// Record: docs/build-records/2026-12-07-proptest-first-targets.md

use proptest::prelude::*;

use super::*;
use crate::prop::{CASES, config};

fn hex64() -> impl Strategy<Value = String> {
    "[0-9a-f]{64}"
}

proptest! {
    #![proptest_config(config(CASES))]

    #[test]
    fn any_cookie_header_is_read_without_a_panic(header in "\\PC{0,120}|(rikuri_session[=; ]{0,3}\\PC{0,10}){1,3}") {
        if let Some(value) = cookie_value(&header) {
            prop_assert!(!value.is_empty());
            let pair = format!("{COOKIE}={value}");
            prop_assert!(header.contains(&pair));
        }
    }

    #[test]
    fn the_session_cookie_is_found_among_others(
        id in hex64(),
        before in prop::collection::vec("[a-z_]{1,12}=[a-z0-9]{0,12}", 0..3),
        after in prop::collection::vec("[a-z_]{1,12}=[a-z0-9]{0,12}", 0..3),
    ) {
        prop_assume!(before.iter().chain(&after).all(|p| !p.starts_with(COOKIE)));
        let mut pairs = before.clone();
        pairs.push(format!("{COOKIE}={id}"));
        pairs.extend(after);
        let header = pairs.join("; ");
        prop_assert_eq!(cookie_value(&header), Some(id.as_str()));
    }

    // A cookie whose name only starts with the session cookie's is not it.
    #[test]
    fn a_longer_cookie_name_is_not_the_session(extra in "[a-z_0-9]{1,8}", id in hex64()) {
        let header = format!("{COOKIE}{extra}={id}");
        prop_assert_eq!(cookie_value(&header), None);
    }

    // verify_record against an independent statement of the rule.
    #[test]
    fn a_record_is_admitted_exactly_by_its_rule(
        issued in any::<u64>(),
        expires in any::<u64>(),
        now in any::<u64>(),
        same_issuer in any::<bool>(),
    ) {
        let record = Record {
            id_sha256: "0".repeat(64),
            csrf: "c".to_owned(),
            issuer: "node-a".to_owned(),
            issued_unix: issued,
            expires_unix: expires,
        };
        let issuer = if same_issuer { "node-a" } else { "node-b" };
        let rule = same_issuer
            && u128::from(issued) <= u128::from(now) + u128::from(SLACK_SECS)
            && now < expires;
        prop_assert_eq!(verify_record(&record, issuer, now), rule);
    }

    // The same rule near its edges, where a random u64 rarely lands.
    #[test]
    fn a_record_near_its_edges(base in 1_000_000u64..u64::MAX / 2, d_issued in -400i64..400, d_expires in -3i64..3) {
        let now = base;
        let issued = now.checked_add_signed(d_issued).unwrap();
        let expires = now.checked_add_signed(d_expires).unwrap();
        let record = Record {
            id_sha256: "0".repeat(64),
            csrf: "c".to_owned(),
            issuer: "node-a".to_owned(),
            issued_unix: issued,
            expires_unix: expires,
        };
        let rule = issued <= now + SLACK_SECS && now < expires;
        prop_assert_eq!(verify_record(&record, "node-a", now), rule);
    }
}
