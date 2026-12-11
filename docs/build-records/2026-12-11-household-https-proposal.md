# Build Record — D29 proposed: one household of nodes (HTTPS, `rikuri.local`, adding nodes and devices)

| | |
|---|---|
| **Date** | 2026-12-11 |
| **Author / session** | Claude (Opus 5.5, Hermes conductor build session on the VPS) for the owner |
| **Branch** | `plan/multi-node-https`, from `main` at `615573d`; worktree `/home/hermes/wt/rikurinode-multi-node-https` |
| **Commits** | `e512beb` (the proposal), then this record's evidence commit |
| **Status** | IN PROGRESS: proposal written, waiting for the owner's review |
| **Change type** | plan proposal (docs only) |

## Intent: the owner's words

- Owner directive of 2026-12-10, "TOP PRIORITY (before every other directive, including the update drill): write a design proposal, docs only, for multi-node HTTPS and device onboarding, as a new plan decision (platform-plan.md decision row(s) plus a Build Record), with options and costs like the other D-rows. The owner reviews it before anything is built; if accepted it is built before stage 1 closes."
- The owner's choices so far, verbatim: "(a) ONE household CA, made by the first node, its key COPIED TO EVERY NODE so the household survives any node dying for good; (b) NO public-domain / public-certificate option; (c) rikuri.local is a shared site over all the owner's nodes, hosted by one node, with an election among running nodes when the host goes down, as in the old node".
- What it must cover (the directive's list): the first certificate covering `<name>.local` and `rikuri.local`; adding a node with a short code from `rikuri.local`; adding a phone or computer with a QR code plus a 6-8 digit code from a signed-in device, landing on that device's CA steps and signing it in; plain-HTTP entry on any node and the `https://` dead end; what a stolen node exposes and how to limit it (name constraints, revocation of a lost node); the election and moving the mDNS name without conflicts; the fit with D10, D11, D28 and existing installs ("all current installs are tests"). "Novice ease of setup is the main criterion. High-risk docs (security architecture): the owner merges."
- Owner answer of 2026-12-10 to the conductor: "the update-drill option (A/B/C) is NOT decided yet; do not build it. First do the top-priority directive: the multi-node HTTPS / device onboarding design proposal (docs only), for the owner to review." The draft update-drill contract stays unpushed in `/home/hermes/wt/rikurinode-n150-update-drill` (commit `006337f`), untouched by this task.

## Task Contract

1. **Outcome:** the owner can review one proposal that says how a household of Rikuri nodes shares one CA, one front door at `rikuri.local`, and simple ways to add nodes and devices, with each option's cost.
2. **Scope:** high-risk (security architecture: the CA, sign-in, node-to-node trust; BUILD-PROCEDURE, "Risk tiers"). Documentation only: a new `docs/architecture/household-https-plan.md`; a new row D29 and one Sources bullet in `docs/architecture/platform-plan.md`; this record. **Not included:** any code; D10's row (clarified only after acceptance, never rewritten); the stage 1 row and the threat model's §4/§5 (the proposal lists T28 to T30 and the stage 1 drill case as what changes on acceptance, because a proposal must not state controls as the plan's until the owner accepts them); the CA-instructions task and the N150 update drill (other directives).
3. **Done when:** the proposal covers every item of the directive's list; every claim about the rewrite is grounded in the tree, every claim about the old node cites a file and line, every outside fact cites a dated source; D29's row has its table's column count; links and anchors resolve; `git diff --check`; the hygiene check; CI's `Full gate (Ubuntu)` on the PR head; one verifier pass (high-risk).
4. **Authority:** these three files; commit, push, a draft PR. The old node read only by absolute path (`~/ref/old-rikurinode`). Web reads for sources. No verifier run by the builder (the conductor runs it). The owner merges.
5. **Limits:** one task; two repair cycles; two review rounds; 90 minutes of wall clock for this session.

## Plan

- [x] One-sentence statement: propose D29, a household design built on the owner's three choices, with costs, alternatives and open choices, for the owner to accept or change.
- [x] Blast radius: documents only; no behaviour changes. If accepted, the later code touches the CA (`tls.rs`), sign-in, a new node-to-node channel and the image's mDNS: high-risk, each its own task.
- [x] Current behaviour characterized before writing (evidence below): the CA's parameters, names, mDNS responder, owner and session model read from the tree at `615573d`.
- [x] Files and order: research (tree, old node, sources) → the proposal → D29 and the Sources bullet → this record → checks → PR.
- [x] Riskiest step: a security claim stated as proven when it is not (name constraints on phones; mDNS behaviour). Each is marked "not yet proven" with the measurement that would prove it.
- [x] I will know this works when the owner can answer the seven numbered choices in the proposal's §10 without asking what they mean, every claim traces to the tree, the old node's code or a source, and CI's full gate passes.

## Facts read (2026-12-11)

The rewrite (`main` at `615573d`):

- `control-plane/crates/rikuri-control/src/tls.rs`: `ca_params()` sets `IsCa::Ca(BasicConstraints::Unconstrained)` and no `name_constraints`; `CA_DAYS = 3650`, `SERVER_DAYS = 397`, `RENEW_WITHIN_DAYS = 30`; new keys P-384 (`NEW_KEYS`), P-256 CAs still read (`CA_KEYS`); `san_names` = the node's names, `127.0.0.1`, `::1` and the LAN address.
- `http.rs` module doc: the plain router "serves only the CA certificate and a redirect to HTTPS".
- `image/rootfs/usr/lib/systemd/resolved.conf.d/90-rikuri-mdns.conf`: `MulticastDNS=yes`; `git grep -i avahi -- image` finds nothing.
- `owner.rs` (one owner, argon2id in `owner.json`), `claim.rs` (10 characters from 31 symbols, 24 hours, retired at 20 wrong tries), `session.rs` (issuer = this node's instance id), `trust.rs` (every LAN client untrusted for the API).
- rcgen 0.14.10 is in `control-plane/Cargo.lock`; its `CertificateParams` has `name_constraints: Option<NameConstraints>` with `GeneralSubtree::{DnsName, IpAddress}` (`rcgen-0.14.10/src/certificate.rs` lines 65, 826-886, in the local cargo registry).
- Lessons register G10 (two-node coordination): "signed messages with forged- and replayed-message tests (EXEC-07)".

The old node (read-only at `~/ref/old-rikurinode`, `f1fa8c3`, 2026-10-05): the table in the proposal's §4 cites each file and line. The two findings that matter most:

- The election never compared peers: `control-plane/src/bin/node_watchdog.rs` lines 764-770, "For now, this node always self-nominates", and line 779, "Future: start aggregate dashboard, publish mDNS".
- Every node published `rikuri.local` unconditionally: `scripts/announce-mdns.sh` line 44, `avahi-publish-address -R rikuri.local "$ACTIVE_IP" &`, while its `CLAUDE.md` line 150 said the name "follows the elected leader".

Outside sources (dated, in the proposal's §9 and the plan's §9):

- `gh api repos/systemd/systemd/issues/34852` → `["open","Add support for publishing additional hostnames with mDNS","2026-11-23T05:34:15Z"]`.
- `gh api repos/chromium/chromium/commits/d98bb87…` → message "Enable anchor constraints enforcement on user added roots ... Enforcing the anchor constraints matches what the platform verifiers were doing on Mac and Windows before we switched to the builtin verifier", dated 2023-02-17.
- RFC 6762 and RFC 5280 fetched as text from rfc-editor.org: RFC 6762 lines 1422-1423 (probes 250 ms apart, three), §8.2 at line 1503, §9 at line 1711 ("MUST cease using the name"), lines 1818-1819 (the TTL for host-name records), §10.1 goodbye packets at line 1842; RFC 5280 lines 5012-5019 in §6.2 ("free to process or ignore such information").
- Chrome 154's Ask-before-HTTP adoption guide and Google's "HTTPS by default" post (search-result page text): non-unique hostnames and local IP addresses are not warned.
- Not read: the Chrome Enterprise policy page beyond its title; a fetch through a `python3 -c` filter was refused by this host's approval policy in single-query mode and was not retried another way. The proposal cites only the title.

## Decisions in this proposal beyond the owner's stated choices ("please confirm")

Each is in the proposal's §10 as an open owner decision, with its cost:

1. Name constraints on the household CA (P1), as a condition of choice (a).
2. A PAKE crate for the node join (P4): a new third-party dependency.
3. The node code's direction: shown on the new node's console, typed at `rikuri.local` (the owner's words, "a short code from rikuri.local", may mean the reverse).
4. The mDNS mechanism for `rikuri.local`: an experiment, own responder first, Avahi second.
5. The household re-key after a stolen node: recommended, not forced.
6. One-time sign-in tickets from `rikuri.local` to each node's pages.
7. Accept A, or choose B or C.

Implementation details that change no funds, data or authority (accepted here, not owner questions): 90-second offline threshold, 10-minute codes, 5 wrong tries, an 8-digit device code (the owner allowed 6 to 8).

## Verify

- [x] Links and anchors in the changed files resolve (command and output in the evidence log).
- [x] D29's row has the table header's `|` count (5 = 5).
- [x] `git diff --check` clean; `python3 scripts/quality/repo_hygiene.py` (evidence log).
- [x] Local full gate: all 11 steps passed at `e512beb` (evidence log; CI's `Full gate (Ubuntu)` is the authority).
- [ ] CI `Full gate (Ubuntu)` on the PR head: Not yet proven.
- [ ] Verifier pass (run by the conductor, not the builder): Not yet proven.

## Evidence log

- 2026-12-11, links and anchors (a scratch checker using GitHub's anchor rules, run on the three changed files): `checked 13 relative links, 0 bad`.
- D29's row: 5 `|` characters, the same as the header `| | Decision | Options and their costs | Recommended |`.
- `git diff --check`: clean. `python3 scripts/quality/repo_hygiene.py` with the files staged: exit 0. The pre-commit hook's gitleaks: "no leaks found".
- Local full gate at `e512beb`, run from the worktree as `RIKURI_UI_LOCAL=1 scripts/quality/full-gate.sh` (Docker available on this host, no live node): steps 1 to 11 ran; the output ends `full-gate: all 11 steps passed`, exit 0. Step 11 warned "advisory audit: no token (GITHUB_TOKEN or GH_TOKEN), so the last run was not checked" (it only warns). `ui/dist` copied from the main checkout before the run; step 8 rebuilt it.
- PR: #216 (draft), https://github.com/rikuripi/rikurinode/pull/216.
