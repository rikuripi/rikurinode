// Property tests of the claim code (THREAT_MODEL.md §6, first targets:
// `claim::normalize`, `claim::attempt`).
// Record: docs/build-records/2026-12-07-proptest-first-targets.md

use proptest::prelude::*;
use secrecy::ExposeSecret;

use super::*;
use crate::prop::{CASES, config};
use crate::state::testing::Scratch;

proptest! {
    #![proptest_config(config(CASES))]

    #[test]
    fn normalize_strips_dashes_and_spaces_and_is_idempotent(input in "\\PC{0,40}") {
        let once = normalize(&input);
        prop_assert!(!once.contains(['-', ' ']));
        prop_assert_eq!(normalize(&once), once.clone());
        prop_assert_eq!(once.to_uppercase(), once);
    }

    #[test]
    fn dashes_and_spaces_anywhere_do_not_change_a_code(
        code in "[A-Za-z0-9]{10}",
        seps in prop::collection::vec("[- ]{0,2}", 11),
    ) {
        let mut typed = String::new();
        for (i, c) in code.chars().enumerate() {
            typed.push_str(&seps[i]);
            typed.push(c);
        }
        typed.push_str(&seps[10]);
        prop_assert_eq!(normalize(&typed), code.to_uppercase());
    }
}

// Slow by design (argon2id on each try): a few cases, a fresh claim each.
proptest! {
    #![proptest_config(config(6))]

    #[test]
    fn any_other_input_against_an_armed_claim_is_refused_and_counted(input in "\\PC{0,24}") {
        let scratch = Scratch::new();
        let dir = StateDir::open(&scratch.0).unwrap();
        let code = arm(&dir, 1_800_000_000).unwrap();
        prop_assume!(normalize(&input) != normalize(code.0.expose_secret()));
        let (verdict, after) = attempt(&dir, &input, 1_800_000_001).unwrap();
        prop_assert_eq!(verdict, Attempt::Refused { counted: true });
        prop_assert_eq!(after.map(|f| f.wrong_tries), Some(1));
        // The right code, typed in lower case, is still accepted after it.
        let typed = code.0.expose_secret().to_lowercase();
        let (verdict, _) = attempt(&dir, &typed, 1_800_000_002).unwrap();
        prop_assert_eq!(verdict, Attempt::Accepted);
    }
}
