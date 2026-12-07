// Property tests of the host and origin checks (THREAT_MODEL.md §6, first
// targets: `from_list`, `host_allowed`, `origin_allowed`).
// Record: docs/build-records/2026-12-07-proptest-first-targets.md

use proptest::prelude::*;

use super::*;
use crate::prop::{CASES, config, timed};

proptest! {
    #![proptest_config(config(CASES))]

    #[test]
    fn any_list_and_header_are_judged_without_a_panic(list in "\\PC{0,60}", header in "\\PC{0,60}") {
        if let Ok(names) = Names::from_list(&list) {
            let (_, quick) = timed(|| (names.host_allowed(&header), names.origin_allowed(&header)));
            prop_assert!(quick);
        }
    }

    // An origin is admitted only as `https://` and an admitted host, nothing
    // after it.
    #[test]
    fn an_admitted_origin_is_https_and_an_admitted_host(origin in "(https?://)?[a-z0-9.:\\[\\]/-]{0,30}") {
        let names = Names::from_list("node.local").unwrap();
        if names.origin_allowed(&origin) {
            let host = origin.strip_prefix("https://").expect("https");
            prop_assert!(!host.is_empty() && !host.contains('/'));
            prop_assert!(names.host_allowed(host));
        }
    }

    // The prefix-match attack: an allowed name followed by anything that is
    // not a port is another host, and refused.
    #[test]
    fn an_allowed_name_with_more_after_it_is_refused(suffix in "[a-z0-9./_@-][a-z0-9./_@-]{0,20}") {
        let names = Names::from_list("node.local").unwrap();
        let host = format!("node.local{suffix}");
        prop_assert!(!names.host_allowed(&host), "{} admitted", host);
        let origin = format!("https://{host}");
        prop_assert!(!names.origin_allowed(&origin), "{} admitted", origin);
    }

    #[test]
    fn an_allowed_name_with_any_port_is_admitted(port in any::<u16>()) {
        let names = Names::from_list("node.local").unwrap();
        let origin = format!("https://node.local:{port}");
        prop_assert!(names.origin_allowed(&origin));
        let upper = format!("NODE.local:{port}");
        prop_assert!(names.host_allowed(&upper));
        let other_scheme = format!("http://node.local:{port}");
        prop_assert!(!names.origin_allowed(&other_scheme));
    }
}
