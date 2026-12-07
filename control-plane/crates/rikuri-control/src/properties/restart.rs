// Property tests of the boot cause entry (THREAT_MODEL.md §6, first target:
// `restart::parse`).
// Record: docs/build-records/2026-12-07-proptest-first-targets.md

use proptest::prelude::*;

use super::*;
use crate::prop::{CASES, config, timed};

const CAUSES: [(&str, RestartCause); 8] = [
    ("kernel-crash", RestartCause::KernelCrash),
    ("watchdog", RestartCause::Watchdog),
    ("rolled-back", RestartCause::RolledBack),
    ("update-applied", RestartCause::UpdateApplied),
    ("clean", RestartCause::Clean),
    ("power-cut", RestartCause::PowerCut),
    ("unknown", RestartCause::Unknown),
    ("first-boot", RestartCause::FirstBoot),
];

proptest! {
    #![proptest_config(config(CASES))]

    #[test]
    fn any_bytes_are_refused_without_a_panic(bytes in prop::collection::vec(any::<u8>(), 0..300)) {
        let (out, quick) = timed(|| parse(&bytes));
        prop_assert!(quick);
        if let Err(why) = out {
            prop_assert!(why.starts_with("not this boot's entry"));
        }
    }

    // Round trip: every entry the boot service can write reads back as
    // written; a cause with the wrong last-alive is refused.
    #[test]
    fn an_entry_reads_back_as_written(
        id in "[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}",
        which in 0usize..8,
        at in any::<u64>(),
        last_alive in proptest::option::of(any::<u64>()),
    ) {
        let (word, cause) = CAUSES[which];
        let alive = last_alive.map_or("null".to_owned(), |t| t.to_string());
        let text = format!(r#"{{"boot_id": "{id}", "at": {at}, "cause": "{word}", "last_alive": {alive}}}"#);
        let fits = match cause {
            RestartCause::Clean | RestartCause::PowerCut => last_alive.is_some(),
            RestartCause::FirstBoot => last_alive.is_none(),
            _ => true,
        };
        match parse(text.as_bytes()) {
            Ok(read) => {
                prop_assert!(fits, "{} read", text);
                prop_assert_eq!(read, LastRestart { cause, at_unix: at, last_alive_unix: last_alive });
            }
            Err(_) => prop_assert!(!fits, "{} refused", text),
        }
    }

    #[test]
    fn a_boot_id_of_another_form_is_refused(id in "[0-9a-fA-F-]{0,40}|[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-fg]{11,13}") {
        let canonical = {
            let groups: Vec<&str> = id.split('-').collect();
            groups.len() == 5
                && groups.iter().zip([8, 4, 4, 4, 12]).all(|(g, n)| {
                    g.len() == n && g.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
                })
        };
        let text = format!(r#"{{"boot_id": "{id}", "at": 1, "cause": "unknown", "last_alive": null}}"#);
        prop_assert_eq!(parse(text.as_bytes()).is_ok(), canonical, "{}", id);
    }
}
