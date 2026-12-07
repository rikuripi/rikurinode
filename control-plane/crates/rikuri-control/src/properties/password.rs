// Property tests of the password policy (THREAT_MODEL.md §6, first target:
// `password::check_policy`).
// Record: docs/build-records/2026-12-07-proptest-first-targets.md

use proptest::prelude::*;

use super::*;
use crate::prop::{CASES, config};

proptest! {
    #![proptest_config(config(CASES))]

    // check_policy against an independent statement of the rule, over strings
    // around both limits, in any script.
    #[test]
    fn a_password_is_admitted_exactly_by_its_rule(password in "\\PC{0,14}|[a-z]{1020,1030}|\\PC{250,300}") {
        let bytes = password.len();
        let chars = password.chars().count();
        match check_policy(&password) {
            Ok(()) => prop_assert!(bytes <= 1024 && chars >= 12, "{} bytes, {} chars admitted", bytes, chars),
            Err(PolicyError::TooLong { bytes: b }) => {
                prop_assert_eq!(b, bytes);
                prop_assert!(bytes > 1024);
            }
            Err(PolicyError::TooShort { chars: c }) => {
                prop_assert_eq!(c, chars);
                prop_assert!(bytes <= 1024 && chars < 12);
            }
        }
    }
}
