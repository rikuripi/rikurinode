//! Adding a node from a signed-in node's page (household plan P4, D31; task
//! 3 part 4b): the API over the host's attempt. Starting needs the password
//! again for this action (a step-up); the page reads where the attempt
//! stands and answers the 6-digit check; every refusal comes back in words.
//! Two real nodes on loopback: the host signed in, the new node with a code
//! armed on its desk as its screen arms it.
//! Record: docs/build-records/2026-12-11-household-t3-join.md

mod common;

// The tests sit in a `#[cfg(test)]` module so that clippy.toml's
// `allow-unwrap-in-tests` covers their helpers too, with no `#[allow]`.
#[cfg(test)]
mod tests {
    use std::net::SocketAddr;
    use std::time::Duration;

    use rikuri_control::join_desk::{Screen, Ticket};
    use rikuri_control::join_host::{TargetError, parse_target};
    use serde_json::{Value, json};

    use super::common::{Node, PASSWORD, Req, claim, hostname_file, ok};

    const JOIN: &str = "/api/household/join";
    const ANSWER: &str = "/api/household/join/answer";

    /// A signed-in owner on `node`.
    struct Owner {
        cookie: String,
        csrf: String,
    }

    async fn owner_of(node: &Node) -> Owner {
        let reply = claim(node, PASSWORD).await;
        assert_eq!(reply.status, 201, "{}", reply.body);
        Owner {
            cookie: reply.session_cookie(),
            csrf: reply.json()["csrf_token"].as_str().unwrap().to_owned(),
        }
    }

    async fn step_up(node: &Node, owner: &Owner, method: &str, path: &str) -> String {
        let reply = ok(
            node,
            Req::post(
                "/api/step-up",
                json!({ "password": PASSWORD, "method": method, "path": path }),
            )
            .cookie(&owner.cookie)
            .csrf(&owner.csrf),
        )
        .await;
        assert_eq!(reply.status, 201, "{}", reply.body);
        reply.json()["token"].as_str().unwrap().to_owned()
    }

    async fn start(node: &Node, owner: &Owner, address: &str, code: &str) -> super::common::Reply {
        let token = step_up(node, owner, "POST", JOIN).await;
        start_with(node, owner, address, code, &token).await
    }

    async fn start_with(
        node: &Node,
        owner: &Owner,
        address: &str,
        code: &str,
        token: &str,
    ) -> super::common::Reply {
        ok(
            node,
            Req::post(JOIN, json!({ "address": address, "code": code }))
                .cookie(&owner.cookie)
                .csrf(&owner.csrf)
                .step_up(token),
        )
        .await
    }

    async fn state(node: &Node, owner: &Owner) -> Value {
        let reply = ok(node, Req::get(JOIN).cookie(&owner.cookie)).await;
        assert_eq!(reply.status, 200, "{}", reply.body);
        reply.json()
    }

    /// Reads the state until it is not `skip`, for up to fifteen seconds.
    async fn state_past(node: &Node, owner: &Owner, skip: &[&str]) -> Value {
        for _ in 0..300 {
            let now = state(node, owner).await;
            if !skip.contains(&now["state"].as_str().unwrap()) {
                return now;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        panic!("the join stayed in {skip:?}");
    }

    async fn answer(node: &Node, owner: &Owner, same: bool) -> super::common::Reply {
        ok(
            node,
            Req::post(ANSWER, json!({ "same": same }))
                .cookie(&owner.cookie)
                .csrf(&owner.csrf),
        )
        .await
    }

    async fn armed(node: &Node) -> (Ticket, String) {
        let mut ticket = node.desk.arm().unwrap();
        match ticket.screen.recv().await.unwrap() {
            Screen::Code(code) => (ticket, code),
            other => panic!("expected the code, got {other:?}"),
        }
    }

    fn address(node: &Node) -> String {
        node.https.to_string()
    }

    /// A node with a name of its own (part 5c: a host lists itself in the
    /// household under it; without one it adds no node).
    async fn named_host() -> Node {
        let host = Node::start().await;
        std::fs::write(hostname_file(&host.scratch), "kitchen\n").unwrap();
        host
    }

    #[tokio::test]
    async fn the_owner_adds_a_node_through_the_page() {
        let host = named_host().await;
        let new = Node::start().await;
        let owner = owner_of(&host).await;
        assert_eq!(state(&host, &owner).await, json!({ "state": "idle" }));
        let (mut ticket, code) = armed(&new).await;

        let started = start(&host, &owner, &address(&new), &code).await;
        assert_eq!(started.status, 202, "{}", started.body);
        let shown = state_past(&host, &owner, &["connecting"]).await;
        assert_eq!(shown["state"], "check", "{shown}");
        let check = shown["check"].as_str().unwrap().to_owned();
        assert_eq!(check.len(), 6, "{check}");
        // The same digits on the new node's screen.
        assert_eq!(
            ticket.screen.recv().await.unwrap(),
            Screen::Check(check.clone())
        );

        let answered = answer(&host, &owner, true).await;
        assert_eq!(answered.status, 204, "{}", answered.body);
        let end = state_past(&host, &owner, &["check", "confirmed", "proven"]).await;
        assert_eq!(end["state"], "added", "{end}");
        let name = end["name"].as_str().unwrap().to_owned();
        assert_eq!(ticket.screen.recv().await.unwrap(), Screen::Proven);
        // No system bus here: the new node joined but keeps its name.
        match ticket.screen.recv().await.unwrap() {
            Screen::Joined(joined) | Screen::Unnamed(joined, _) => assert_eq!(joined, name),
            other => panic!("expected the node joined, got {other:?}"),
        }
        // The end stays readable for the page.
        assert_eq!(
            state(&host, &owner).await,
            json!({ "state": "added", "name": name })
        );
        host.stop().await;
        new.stop().await;
    }

    #[tokio::test]
    async fn starting_needs_the_password_again_for_this_action() {
        let host = named_host().await;
        let new = Node::start().await;
        let owner = owner_of(&host).await;
        let (_ticket, code) = armed(&new).await;

        let bare = ok(
            &host,
            Req::post(JOIN, json!({ "address": address(&new), "code": code }))
                .cookie(&owner.cookie)
                .csrf(&owner.csrf),
        )
        .await;
        assert_eq!(bare.status, 403, "{}", bare.body);
        assert_eq!(bare.json()["error"], "step-up required");

        let other = step_up(&host, &owner, "PUT", "/api/owner/password").await;
        let shopped = start_with(&host, &owner, &address(&new), &code, &other).await;
        assert_eq!(shopped.status, 403, "{}", shopped.body);
        assert_eq!(state(&host, &owner).await, json!({ "state": "idle" }));

        // A wrong password mints nothing.
        let wrong = ok(
            &host,
            Req::post(
                "/api/step-up",
                json!({ "password": "wrong", "method": "POST", "path": JOIN }),
            )
            .cookie(&owner.cookie)
            .csrf(&owner.csrf),
        )
        .await;
        assert_eq!(wrong.status, 401, "{}", wrong.body);

        let token = step_up(&host, &owner, "POST", JOIN).await;
        let started = start_with(&host, &owner, &address(&new), &code, &token).await;
        assert_eq!(started.status, 202, "{}", started.body);
        // Used once: the same token starts nothing more.
        let again = start_with(&host, &owner, &address(&new), &code, &token).await;
        assert_eq!(again.status, 403, "{}", again.body);
        host.stop().await;
        new.stop().await;
    }

    #[tokio::test]
    async fn a_signed_out_or_forged_request_reaches_nothing() {
        let host = named_host().await;
        let owner = owner_of(&host).await;
        assert_eq!(ok(&host, Req::get(JOIN)).await.status, 401);
        let no_csrf = ok(
            &host,
            Req::post(ANSWER, json!({ "same": true })).cookie(&owner.cookie),
        )
        .await;
        assert_eq!(no_csrf.status, 403, "{}", no_csrf.body);
        let signed_out = ok(&host, Req::post(ANSWER, json!({ "same": true }))).await;
        assert_eq!(signed_out.status, 401, "{}", signed_out.body);
        host.stop().await;
    }

    #[tokio::test]
    async fn a_check_the_owner_says_differs_adds_nothing() {
        let host = named_host().await;
        let new = Node::start().await;
        let owner = owner_of(&host).await;
        let (mut ticket, code) = armed(&new).await;
        assert_eq!(
            start(&host, &owner, &address(&new), &code).await.status,
            202
        );
        let shown = state_past(&host, &owner, &["connecting"]).await;
        assert_eq!(shown["state"], "check", "{shown}");
        assert!(matches!(ticket.screen.recv().await, Some(Screen::Check(_))));

        assert_eq!(answer(&host, &owner, false).await.status, 204);
        let end = state_past(&host, &owner, &["check"]).await;
        assert_eq!(end["state"], "refused", "{end}");
        assert!(!end["why"].as_str().unwrap().is_empty(), "{end}");
        // The new node never saw a proof: its screen shows a refusal, not
        // `proven`.
        assert!(matches!(
            ticket.screen.recv().await,
            Some(Screen::Refused(_))
        ));
        host.stop().await;
        new.stop().await;
    }

    #[tokio::test]
    async fn a_wrong_code_is_refused_in_words_on_both_sides() {
        let host = named_host().await;
        let new = Node::start().await;
        let owner = owner_of(&host).await;
        let (mut ticket, code) = armed(&new).await;
        let first = if code.starts_with('0') { '1' } else { '0' };
        let wrong = format!("{first}{}", &code[1..]);
        assert_eq!(
            start(&host, &owner, &address(&new), &wrong).await.status,
            202
        );
        assert_eq!(
            state_past(&host, &owner, &["connecting"]).await["state"],
            "check"
        );
        assert!(matches!(ticket.screen.recv().await, Some(Screen::Check(_))));
        assert_eq!(answer(&host, &owner, true).await.status, 204);
        let end = state_past(&host, &owner, &["check", "confirmed"]).await;
        assert_eq!(end["state"], "refused", "{end}");
        assert!(!end["why"].as_str().unwrap().is_empty(), "{end}");
        assert!(matches!(
            ticket.screen.recv().await,
            Some(Screen::Refused(_))
        ));
        host.stop().await;
        new.stop().await;
    }

    /// A host still under the setup name has no name to list itself under
    /// in a household: the page gets the refusal in words, and the new node
    /// is never reached.
    #[tokio::test]
    async fn a_host_still_under_the_setup_name_adds_no_node() {
        let host = Node::start().await;
        std::fs::write(hostname_file(&host.scratch), "rikurisetup\n").unwrap();
        let new = Node::start().await;
        let owner = owner_of(&host).await;
        let (mut ticket, code) = armed(&new).await;
        assert_eq!(
            start(&host, &owner, &address(&new), &code).await.status,
            202
        );
        let end = state_past(&host, &owner, &["connecting"]).await;
        assert_eq!(
            end,
            json!({ "state": "refused", "why": "this node has no name of its own yet: name it on its page first" })
        );
        assert!(
            ticket.screen.try_recv().is_err(),
            "the new node was reached"
        );
        host.stop().await;
        new.stop().await;
    }

    #[tokio::test]
    async fn an_answer_without_a_check_is_refused() {
        let host = named_host().await;
        let owner = owner_of(&host).await;
        let reply = answer(&host, &owner, true).await;
        assert_eq!(reply.status, 409, "{}", reply.body);
        assert_eq!(reply.json()["error"], "no check is waiting for an answer");
        host.stop().await;
    }

    #[tokio::test]
    async fn one_node_is_added_at_a_time() {
        let host = named_host().await;
        let new = Node::start().await;
        let owner = owner_of(&host).await;
        let (_ticket, code) = armed(&new).await;
        assert_eq!(
            start(&host, &owner, &address(&new), &code).await.status,
            202
        );
        let second = start(&host, &owner, &address(&new), &code).await;
        assert_eq!(second.status, 409, "{}", second.body);
        assert_eq!(
            second.json()["error"],
            "another node is being added: wait until it ends"
        );
        host.stop().await;
        new.stop().await;
    }

    #[tokio::test]
    async fn a_bad_address_or_code_is_refused_before_anything_starts() {
        let host = named_host().await;
        let owner = owner_of(&host).await;
        let token = step_up(&host, &owner, "POST", JOIN).await;
        for (address, code, error) in [
            (
                "8.8.8.8",
                "1234-5678",
                "a node can be added only from an address on your home network",
            ),
            (
                "rikuri02.local",
                "1234-5678",
                "type the address the new node's screen shows, for example 192.168.1.23",
            ),
            (
                "127.0.0.1:1",
                "1234",
                "type the 8-digit code the new node's screen shows",
            ),
        ] {
            let reply = start_with(&host, &owner, address, code, &token).await;
            assert_eq!(reply.status, 400, "{address} {code}: {}", reply.body);
            assert_eq!(reply.json()["error"], error, "{address} {code}");
            assert_eq!(state(&host, &owner).await, json!({ "state": "idle" }));
        }
        // A typing mistake does not use up the password step: the same token
        // starts the corrected attempt.
        let reply = start_with(&host, &owner, "127.0.0.1:1", "1234-5678", &token).await;
        assert_eq!(reply.status, 202, "{}", reply.body);
        let end = state_past(&host, &owner, &["connecting"]).await;
        assert_eq!(end["state"], "refused", "{end}");
        assert!(
            end["why"]
                .as_str()
                .unwrap()
                .starts_with("could not reach 127.0.0.1:1"),
            "{end}"
        );
        host.stop().await;
    }

    #[test]
    fn a_typed_address_is_read_as_the_new_nodes_screen_shows_it() {
        let at = |s: &str| -> SocketAddr { s.parse().unwrap() };
        for (typed, want) in [
            ("192.168.1.23", at("192.168.1.23:443")),
            (" 192.168.1.23 ", at("192.168.1.23:443")),
            ("http://192.168.1.23", at("192.168.1.23:443")),
            ("https://192.168.1.23/", at("192.168.1.23:443")),
            ("http://192.168.1.23/", at("192.168.1.23:443")),
            ("10.0.0.5:18443", at("10.0.0.5:18443")),
            ("172.16.4.4", at("172.16.4.4:443")),
            ("169.254.10.1", at("169.254.10.1:443")),
            ("127.0.0.1:8443", at("127.0.0.1:8443")),
            ("[fe80::1]", at("[fe80::1]:443")),
            ("[fd00::2]:4443", at("[fd00::2]:4443")),
            ("fd00::2", at("[fd00::2]:443")),
            ("http://[fe80::1]/", at("[fe80::1]:443")),
        ] {
            assert_eq!(parse_target(typed), Ok(want), "{typed:?}");
        }
        for typed in [
            "8.8.8.8",
            "1.1.1.1:443",
            "[2001:db8::1]",
            "http://93.184.216.34/",
        ] {
            assert_eq!(
                parse_target(typed),
                Err(TargetError::NotHomeNetwork),
                "{typed:?}"
            );
        }
        for typed in [
            "",
            "rikuri02.local",
            "192.168.1.23/add",
            "http://192.168.1.23/x",
            "192.168.1.23:0",
            "192.168.1.23:99999",
            "ftp://192.168.1.23",
            "192.168.1",
            "0.0.0.0",
            "[::]",
            "user@192.168.1.23",
        ] {
            assert_eq!(
                parse_target(typed),
                Err(TargetError::NotAnAddress),
                "{typed:?}"
            );
        }
    }
}
