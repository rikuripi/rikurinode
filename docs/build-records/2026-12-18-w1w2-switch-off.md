# Build Record — switch off the join and the election (household plan §11 R9, W1 and W2)

| | |
|---|---|
| **Date** | 2026-12-18 |
| **Author / session** | Claude (builder, Hermes conductor, unattended) |
| **Branch** | `rework/w1w2-switch-off` (worktree `~/wt/rikurinode-w1w2-switch-off`) |
| **Commits** | (fill at close-out) |
| **Status** | IN PROGRESS |
| **Change type** | refactor (feature removal) |

## Task Contract

1. **Outcome:** the node the N150 drill runs on is the one Stage 1 ships: a single node, with nothing on its screen, pages, API or ports that offers joining a second node or hosting `rikuri.local`, and every such entry point refusing in words.
2. **Scope:** household-https-plan.md §11 R9's W1 (the join: the join desk and its screen socket, the join's ALPN, `POST`/`GET /api/household/join`, `POST /api/household/join/answer`, `/add-node` and its link, the screen's `JOIN` offer and handling, the `join*.rs` modules) and W2 (the peer desk, the host loop, the mDNS responder, the peer ALPN, `rikuri.local` admitted as a host and an origin, `GET /api/household`, `/household`, `front_page.rs`, the modules `election.rs`, `hosting.rs`, `host_loop.rs`, `responder.rs`, `mdns.rs`, `peer_link.rs`, `peer_tls.rs`, `peer_beat.rs`), their tests, pages, runbooks and threat-model rows; the plan's §8 status and §11.11 answers (owner, 2026-12-18); the R7a "No one" claim row and T29's takeover consequence (red-team H1, H2). **High-risk** (routes, the HTTPS listener, the boot path, the image's network services). **Not included:** W3 (the node key, the registry and signed messages, `key_lost.rs`, `LEAVE`, `rikuri.local` in the certificate): the owner answered §11.11 question 17 with (a) but did not lift W3 into this task (owner, 2026-12-18); the connection cap (red-team H4) and the smoke dechunk overflow (H6).
3. **Done when:** the red tests in `tests/single_node.rs` fail on `origin/main` (`26ced35`) and pass on the change; the refusals are shown on the real daemon binary (a recorded run: the routes, the pages, both ALPNs, no UDP 5353 socket, `Host: rikuri.local` refused); the smoke run passes; the local full gate's steps pass; CI's `Full gate (Ubuntu)` and the CI VM drill (`image.yml`) are green on the PR head.
4. **Authority:** files in this worktree; `scripts/cargo.sh`, `safe-run.sh`, `ui.sh` and `full-gate.sh` with `RIKURI_UI_LOCAL=1` (this server runs no node); push of the task branch and a draft PR. The independent verifier is required (high-risk), run by the conductor. The owner merges.
5. **Limits:** one task; at most two repair cycles and two review rounds; the conductor's 90-minute session budget (more sessions may follow under `CONTINUE`).

## 0. Intent — the owner's words

- [x] Problem: "switch off the merged join and election code as household-https-plan.md section 11 R9 lists it (W1 ... W2 ...), so the drill runs on the image Stage 1 ships" (owner, 2026-12-18, via the conductor).
- [x] Outcome: "Per the standing rule nothing dormant or half-working stays: each removed feature refuses and says a second node is not offered in Stage 1; red tests first; the smoke run and the CI VM drill prove the single-node path still works."
- [x] Red-team findings closed by this work (`~/reviews/rikurinode/redteam-pr226-b1dd713e7-glm-20261218T210129Z.md`): **H2** (a relay that learns the join code takes over the new node: the join is removed), **H3** (one spoofed mDNS answer withdraws the node from `rikuri.local` for 90 s: the responder is removed), **H5** (a peer without the code holds the join desk busy for 300 s: the join desk is removed). H5's red test is not carried: the code it tests does not survive (the owner: "carry H5's red test only if the code it tests survives").
- [x] Owner approved the intent: the conductor's owner answer of 2026-12-18 ("option 4"), lifting directive 5 for this one task.

## 0b. Spec

- The refusal text, on every entry point: "Adding a second node is not offered in this version of Rikuri." (§11 R9's wording).
- API routes: `404` with the usual `ErrorReply` body (`{"error": "<the text>"}`), to anyone, before any sign-in check (refusing reveals nothing; a `401` would suggest signing in helps). Pages `/add-node` and `/household`: `404`, `text/plain`, the text. An accepted detail, not an owner question: which status a refusal returns changes no funds, data or authority.
- ALPN: the server offers `http/1.1` only; a client offering only `rikuri-join/1` or `rikuri-peer-v1` gets rustls's `no_application_protocol` alert at the handshake.
- The screen: no `JOIN` offer; `JOIN` typed shows the text and changes nothing; Enter goes back.
- The modules are removed, not left unused (standing rule (a)); the code stays in git history for R11.

## Evidence log

```
Red run, origin/main 26ced35 + tests/single_node.rs only (2026-12-18):
$ SAFE_RUN_ALLOW_NO_NAMESPACE=1 ../scripts/quality/safe-run.sh ../scripts/cargo.sh test --locked --offline -p rikuri-control --test single_node
tests::the_add_node_and_household_pages_refuse_as_not_offered: /add-node: <!doctype html> ... left: 200 right: 404
tests::the_join_and_household_api_refuse_as_not_offered: POST /api/household/join: {"error":"sign-in required"} left: 401 right: 404
tests::the_join_and_peer_protocols_are_refused_at_the_handshake: rikuri-join/1 was accepted: Ok(Some([114, 105, 107, ...]))
tests::the_screen_offers_no_join_and_refuses_it_in_words: panicked at single_node.rs:124 (the first screen contains "JOIN")
test result: FAILED. 0 passed; 4 failed
```
