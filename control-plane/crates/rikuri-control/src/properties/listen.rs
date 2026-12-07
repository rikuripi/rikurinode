// Property tests of the listen address (THREAT_MODEL.md §6, first target:
// `listen::parse`).
// Record: docs/build-records/2026-12-07-proptest-first-targets.md

use std::net::SocketAddr;

use proptest::prelude::*;

use super::*;
use crate::prop::{CASES, config};

proptest! {
    #![proptest_config(config(CASES))]

    #[test]
    fn any_text_is_judged_without_a_panic(spec in "\\PC{0,40}|[0-9.:\\[\\]a-f]{0,30}") {
        match parse(ENV, &spec) {
            Ok(addr) => prop_assert_eq!(Ok(addr), spec.parse::<SocketAddr>().map_err(|_| ())),
            Err(ListenError::Unparsable { var, spec: kept }) => {
                prop_assert_eq!(var, ENV);
                prop_assert_eq!(kept, spec);
            }
        }
    }

    // Flow info is not part of an address's text (std), so the generated
    // address keeps only what `ip:port` can say.
    #[test]
    fn every_address_reads_back(ip in any::<std::net::IpAddr>(), port in any::<u16>()) {
        let addr = SocketAddr::new(ip, port);
        prop_assert_eq!(parse(ENV, &addr.to_string()).unwrap(), addr);
    }
}
