//! The host's side of a node join (household plan P4, task 3 part 4): from
//! this node to a new node's real HTTPS listener (the test node, as main.rs
//! serves it), one attempt at a time, stopping at the check for the owner's
//! answer, every refusal in words.
//! Record: docs/build-records/2026-12-11-household-t3-join.md

mod common;

// The tests sit in a `#[cfg(test)]` module so that clippy.toml's
// `allow-unwrap-in-tests` covers their helpers too, with no `#[allow]`.
#[cfg(test)]
mod tests {
    use std::time::Duration;

    use rikuri_control::join::Code;
    use rikuri_control::join_desk::{Screen, Ticket};
    use rikuri_control::join_host::{HostError, HostJoins, HostState};
    use tokio::sync::watch;

    use super::common::Node;

    fn code_of(ticket: &mut Ticket) -> Code {
        match ticket.screen.try_recv().unwrap() {
            Screen::Code(text) => Code::parse(&text).unwrap(),
            other => panic!("expected the code, got {other:?}"),
        }
    }

    /// Waits for the first state that is not `Connecting`; when
    /// `past_confirm`, for the attempt's end (after an answer, the check
    /// stays shown until the new node has replied).
    async fn settled(rx: &mut watch::Receiver<HostState>, past_confirm: bool) -> HostState {
        tokio::time::timeout(Duration::from_secs(10), async {
            loop {
                let state = rx.borrow_and_update().clone();
                let waiting = matches!(state, HostState::Connecting)
                    || (past_confirm
                        && matches!(state, HostState::Confirmed | HostState::Check(_)));
                if !waiting {
                    return state;
                }
                rx.changed().await.unwrap();
            }
        })
        .await
        .unwrap()
    }

    fn target(node: &Node) -> String {
        format!("127.0.0.1:{}", node.https.port())
    }

    #[tokio::test]
    async fn the_owner_confirms_the_same_check_and_the_new_node_accepts_the_code() {
        let node = Node::start().await;
        let mut ticket = node.desk.arm().unwrap();
        let code = code_of(&mut ticket);
        let host = HostJoins::new();
        let mut rx = host.start(target(&node), code).unwrap();
        let HostState::Check(check) = settled(&mut rx, false).await else {
            panic!("no check")
        };
        assert_eq!(ticket.screen.recv().await, Some(Screen::Check(check)));
        host.confirm(true).unwrap();
        assert_eq!(settled(&mut rx, true).await, HostState::Proven);
        assert_eq!(ticket.screen.recv().await, Some(Screen::Proven));
        node.stop().await;
    }

    #[tokio::test]
    async fn a_check_the_owner_does_not_confirm_proves_nothing() {
        let node = Node::start().await;
        let mut ticket = node.desk.arm().unwrap();
        let code = code_of(&mut ticket);
        let host = HostJoins::new();
        let mut rx = host.start(target(&node), code.clone()).unwrap();
        assert!(matches!(settled(&mut rx, false).await, HostState::Check(_)));
        host.confirm(false).unwrap();
        assert_eq!(
            settled(&mut rx, true).await,
            HostState::Refused("the check was not confirmed: the join was stopped".to_owned())
        );
        // The new node counted no try: the same code still joins.
        let mut rx = host.start(target(&node), code).unwrap();
        assert!(matches!(settled(&mut rx, false).await, HostState::Check(_)));
        host.confirm(true).unwrap();
        assert_eq!(settled(&mut rx, true).await, HostState::Proven);
        node.stop().await;
    }

    #[tokio::test]
    async fn a_wrong_code_is_refused_by_the_new_node() {
        let node = Node::start().await;
        let mut ticket = node.desk.arm().unwrap();
        let right = code_of(&mut ticket);
        let wrong = if right == Code::parse("00000000").unwrap() {
            Code::parse("11111111").unwrap()
        } else {
            Code::parse("00000000").unwrap()
        };
        let host = HostJoins::new();
        let mut rx = host.start(target(&node), wrong).unwrap();
        assert!(matches!(settled(&mut rx, false).await, HostState::Check(_)));
        host.confirm(true).unwrap();
        let HostState::Refused(why) = settled(&mut rx, true).await else {
            panic!("not refused")
        };
        assert!(why.contains("refused the code"), "{why}");
        node.stop().await;
    }

    #[tokio::test]
    async fn one_attempt_at_a_time_and_no_answer_without_a_check() {
        let node = Node::start().await;
        let mut ticket = node.desk.arm().unwrap();
        let code = code_of(&mut ticket);
        let host = HostJoins::new();
        assert_eq!(host.confirm(true).err(), Some(HostError::NoCheck));
        let mut rx = host.start(target(&node), code.clone()).unwrap();
        assert!(matches!(settled(&mut rx, false).await, HostState::Check(_)));
        assert_eq!(host.start(target(&node), code).err(), Some(HostError::Busy));
        host.confirm(true).unwrap();
        assert_eq!(settled(&mut rx, true).await, HostState::Proven);
        assert_eq!(host.confirm(true).err(), Some(HostError::NoCheck));
        node.stop().await;
    }

    #[tokio::test]
    async fn a_node_with_no_code_on_its_screen_ends_the_attempt_visibly() {
        let node = Node::start().await;
        let host = HostJoins::new();
        let mut rx = host
            .start(target(&node), Code::parse("12345678").unwrap())
            .unwrap();
        let HostState::Refused(why) = settled(&mut rx, false).await else {
            panic!("not refused")
        };
        assert!(why.contains("other node"), "{why}");
        node.stop().await;
    }

    #[tokio::test]
    async fn an_address_where_nothing_listens_is_refused_in_words() {
        let closed = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = closed.local_addr().unwrap().port();
        drop(closed);
        let host = HostJoins::new();
        let mut rx = host
            .start(
                format!("127.0.0.1:{port}"),
                Code::parse("12345678").unwrap(),
            )
            .unwrap();
        let HostState::Refused(why) = settled(&mut rx, false).await else {
            panic!("not refused")
        };
        assert!(why.contains("could not reach"), "{why}");
        // A finished attempt frees the slot.
        assert!(
            host.start(
                format!("127.0.0.1:{port}"),
                Code::parse("12345678").unwrap()
            )
            .is_ok()
        );
    }

    #[test]
    fn every_host_error_says_what_happened() {
        assert_eq!(
            HostError::Busy.to_string(),
            "another node is being added: wait until it ends"
        );
        assert_eq!(
            HostError::NoCheck.to_string(),
            "no check is waiting for an answer"
        );
    }
}
