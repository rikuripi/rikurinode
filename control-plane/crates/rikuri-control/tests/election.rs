// Who hosts `rikuri.local` (household HTTPS plan P8): the election's rule,
// each case and each boundary of the 90-second silence window.
// Record: docs/build-records/2026-12-13-household-t4b-election.md

use std::collections::HashMap;

use rikuri_control::election::{Beat, Choice, SILENT_AFTER, View, choose, heard_host};
use rikuri_control::household::Member;

const START: u64 = 1_800_000_000;
/// Past the start window.
const LATER: u64 = START + 1000;

fn member(uuid: &str, joined: u32) -> Member {
    Member {
        uuid: uuid.to_owned(),
        name: format!("node-{joined}"),
        key: String::new(),
        joined,
        removed: false,
        pending: false,
    }
}

fn three() -> Vec<Member> {
    vec![member("a", 1), member("b", 2), member("c", 3)]
}

fn beats(list: &[(&str, u64, bool)]) -> HashMap<String, Beat> {
    list.iter()
        .map(|(u, at, hosting)| {
            (
                u.to_string(),
                Beat {
                    at: *at,
                    hosting: *hosting,
                },
            )
        })
        .collect()
}

fn decide(
    me: &str,
    members: Option<&[Member]>,
    heard: &[(&str, u64, bool)],
    hosting: bool,
    now: u64,
) -> Choice {
    let b = beats(heard);
    choose(&View {
        me,
        members,
        beats: &b,
        hosting,
        started: START,
        now,
    })
}

#[test]
fn the_silence_window_is_90_seconds() {
    assert_eq!(SILENT_AFTER, 90);
}

#[test]
fn a_node_without_a_registry_hosts_at_once() {
    assert_eq!(decide("a", None, &[], false, START), Choice::Host);
    assert_eq!(decide("a", None, &[], true, START), Choice::Host);
}

#[test]
fn a_node_alone_in_its_registry_hosts_at_once() {
    let alone = vec![member("a", 1)];
    assert_eq!(decide("a", Some(&alone), &[], false, START), Choice::Host);
    // Others removed or still joining do not count as company.
    let mut m = three();
    m[1].removed = true;
    m[2].pending = true;
    assert_eq!(decide("a", Some(&m), &[], false, START), Choice::Host);
}

#[test]
fn a_node_just_started_waits_one_window_before_taking_the_name() {
    let m = three();
    assert_eq!(decide("a", Some(&m), &[], false, START), Choice::Wait);
    assert_eq!(decide("a", Some(&m), &[], false, START + 89), Choice::Wait);
    assert_eq!(decide("a", Some(&m), &[], false, START + 90), Choice::Host);
    // A clock behind the start is still waiting, never a takeover.
    assert_eq!(decide("a", Some(&m), &[], false, START - 5), Choice::Wait);
}

#[test]
fn the_lowest_join_number_running_takes_a_free_name() {
    let m = three();
    // b and c are heard, nobody hosts: a, the lowest, takes it.
    let heard = [("b", LATER - 10, false), ("c", LATER - 10, false)];
    assert_eq!(decide("a", Some(&m), &heard, false, LATER), Choice::Host);
    // b yields to a running a.
    let heard = [("a", LATER - 89, false), ("c", LATER - 10, false)];
    assert_eq!(decide("b", Some(&m), &heard, false, LATER), Choice::Yield);
    // a silent for 90 seconds is not running: b takes it, c yields to b.
    let heard = [("a", LATER - 90, false), ("c", LATER - 10, false)];
    assert_eq!(decide("b", Some(&m), &heard, false, LATER), Choice::Host);
    let heard = [("a", LATER - 90, false), ("b", LATER - 10, false)];
    assert_eq!(decide("c", Some(&m), &heard, false, LATER), Choice::Yield);
    // Never heard at all is not running either.
    assert_eq!(
        decide("b", Some(&m), &[("c", LATER, false)], false, LATER),
        Choice::Host
    );
}

#[test]
fn a_host_keeps_the_name_and_a_returning_node_does_not_take_it_back() {
    let m = three();
    // b hosts; a is back and running: b keeps it, a yields.
    assert_eq!(
        decide("b", Some(&m), &[("a", LATER - 5, false)], true, LATER),
        Choice::Host
    );
    assert_eq!(
        decide("a", Some(&m), &[("b", LATER - 5, true)], false, LATER),
        Choice::Yield
    );
    // c hosts; a sees it hosting through its heartbeat: a yields, b yields.
    let heard = [("b", LATER - 5, false), ("c", LATER - 5, true)];
    assert_eq!(decide("a", Some(&m), &heard, false, LATER), Choice::Yield);
    // A host heard 89 s ago still hosts; at 90 s it is gone and a takes over.
    assert_eq!(
        decide("a", Some(&m), &[("c", LATER - 89, true)], false, LATER),
        Choice::Yield
    );
    assert_eq!(
        decide("a", Some(&m), &[("c", LATER - 90, true)], false, LATER),
        Choice::Host
    );
}

#[test]
fn a_known_host_is_yielded_to_even_inside_the_start_window() {
    let m = three();
    assert_eq!(
        decide("a", Some(&m), &[("b", START, true)], false, START + 1),
        Choice::Yield
    );
    // And a node that hosts keeps hosting inside it.
    assert_eq!(decide("a", Some(&m), &[], true, START + 1), Choice::Host);
}

#[test]
fn of_two_hosts_heard_at_once_the_lower_join_number_keeps_the_name() {
    let m = three();
    assert_eq!(
        decide("b", Some(&m), &[("c", LATER - 5, true)], true, LATER),
        Choice::Host
    );
    assert_eq!(
        decide("c", Some(&m), &[("b", LATER - 5, true)], true, LATER),
        Choice::Yield
    );
    assert_eq!(
        decide("a", Some(&m), &[("c", LATER - 5, true)], true, LATER),
        Choice::Host
    );
}

#[test]
fn removed_pending_and_unknown_nodes_count_for_nothing() {
    let mut m = three();
    m[0].removed = true;
    // a is removed: its heartbeat, hosting or not, is ignored; b takes it.
    assert_eq!(
        decide(
            "b",
            Some(&m),
            &[("a", LATER - 5, true), ("c", LATER - 5, false)],
            false,
            LATER
        ),
        Choice::Host
    );
    let mut m = three();
    m[0].pending = true;
    assert_eq!(
        decide(
            "b",
            Some(&m),
            &[("a", LATER - 5, true), ("c", LATER - 5, false)],
            false,
            LATER
        ),
        Choice::Host
    );
    // A heartbeat from a UUID not in the registry is ignored.
    let m = three();
    let heard = [
        ("zz", LATER - 5, true),
        ("b", LATER - 5, false),
        ("c", LATER - 5, false),
    ];
    assert_eq!(decide("a", Some(&m), &heard, false, LATER), Choice::Host);
}

#[test]
fn a_removed_pending_or_unlisted_node_never_hosts() {
    let mut m = three();
    m[0].removed = true;
    assert_eq!(decide("a", Some(&m), &[], true, LATER), Choice::Yield);
    let mut m = three();
    m[0].pending = true;
    assert_eq!(decide("a", Some(&m), &[], true, LATER), Choice::Yield);
    let m = three();
    assert_eq!(decide("x", Some(&m), &[], true, LATER), Choice::Yield);
}

#[test]
fn a_heartbeat_dated_ahead_of_this_clock_counts_as_running() {
    // The message layer admits a 60-second skew (P5); such a node is running.
    let m = three();
    assert_eq!(
        decide("b", Some(&m), &[("a", LATER + 30, false)], false, LATER),
        Choice::Yield
    );
}

/// The host `me` sees (verifier I1 at cb2dd57, owner 2026-12-14): the node
/// a sign-in ticket is taken from.
fn host_seen(
    me: &str,
    members: Option<&[Member]>,
    heard: &[(&str, u64, bool)],
    hosting: bool,
) -> Option<String> {
    let b = beats(heard);
    heard_host(&View {
        me,
        members,
        beats: &b,
        hosting,
        started: START,
        now: LATER,
    })
    .map(|m| m.uuid.clone())
}

#[test]
fn the_host_seen_is_the_lowest_joined_running_current_node_that_says_it_hosts() {
    let m = three();
    let some = |s: &str| Some(s.to_owned());
    // No registry, or nobody heard hosting: no host, even when a node is
    // the earliest joined and running.
    assert_eq!(host_seen("b", None, &[], false), None);
    assert_eq!(
        host_seen("b", Some(&m), &[("a", LATER - 5, false)], false),
        None
    );
    // A host heard; another node saying it does not.
    let heard = [("a", LATER - 5, true), ("c", LATER - 5, false)];
    assert_eq!(host_seen("b", Some(&m), &heard, false), some("a"));
    // Two heard hosting: the lower join number.
    let heard = [("c", LATER - 5, true), ("a", LATER - 5, true)];
    assert_eq!(host_seen("b", Some(&m), &heard, false), some("a"));
    // This node hosting counts by its own flag, never by a beat.
    assert_eq!(
        host_seen("b", Some(&m), &[("c", LATER - 5, true)], true),
        some("b")
    );
    assert_eq!(
        host_seen("b", Some(&m), &[("b", LATER - 5, true)], false),
        None
    );
    assert_eq!(
        host_seen("a", Some(&m), &[("c", LATER - 5, true)], false),
        some("c")
    );
    // Silent at the window's edge: 89 s heard, 90 s not.
    let edge = |ago| host_seen("b", Some(&m), &[("c", LATER - ago, true)], false);
    assert_eq!(edge(SILENT_AFTER - 1), some("c"));
    assert_eq!(edge(SILENT_AFTER), None);
    // Removed, pending or unlisted: never the host, even heard hosting.
    let mut gone = three();
    gone[0].removed = true;
    gone[2].pending = true;
    let heard = [
        ("a", LATER - 5, true),
        ("c", LATER - 5, true),
        ("zz", LATER - 5, true),
    ];
    assert_eq!(host_seen("b", Some(&gone), &heard, false), None);
}
