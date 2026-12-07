// Property tests of the step-up action key (THREAT_MODEL.md §6, first target:
// `stepup::normalize`).
// Record: docs/build-records/2026-12-07-proptest-first-targets.md

use proptest::prelude::*;

use super::*;
use crate::prop::{CASES, config};

proptest! {
    #![proptest_config(config(CASES))]

    #[test]
    fn normalize_is_idempotent_and_canonical(method in "\\PC{0,12}", path in "\\PC{0,40}|[/?#a-zA-Z]{0,12}") {
        let a = Action::normalize(&method, &path);
        prop_assert_eq!(Action::normalize(&a.method, &a.path), a.clone());
        prop_assert!(!a.path.contains(['?', '#']));
        prop_assert!(!a.path.is_empty());
        prop_assert!(a.path == "/" || !a.path.ends_with('/'));
        prop_assert_eq!(a.method.to_ascii_uppercase(), a.method.clone());
        prop_assert_eq!(a.method.trim(), a.method.as_str());
        prop_assert_eq!(a.path.to_ascii_lowercase(), a.path.clone());
    }

    // What follows `?` or `#`, case, and trailing slashes never name another
    // action.
    #[test]
    fn a_query_or_trailing_slashes_keep_the_action(
        path in "/[a-zA-Z]{1,8}(/[a-z]{1,8}){0,3}",
        slashes in "/{0,3}",
        tail in "([?#]\\PC{0,20})?",
    ) {
        let typed = format!("{path}{slashes}{tail}");
        prop_assert_eq!(Action::normalize(" post", &typed), Action::normalize("POST", &path.to_lowercase()));
    }

    // Two different paths stay two actions.
    #[test]
    fn different_paths_are_different_actions(a in "/[a-z]{1,8}", b in "/[a-z]{1,8}") {
        prop_assume!(a != b);
        prop_assert_ne!(Action::normalize("POST", &a), Action::normalize("POST", &b));
    }
}
