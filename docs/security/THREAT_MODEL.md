# Rikuri Node threat model

**Status: adopted design requirements, 2026-10-18 (owner: "Our security
should fit the node like a glove. Can't be an after thought."); runtime
protection Not yet proven.** This is the companion to
[AGENTS.md > Security baseline](../../AGENTS.md#security-baseline) and to the
[platform plan's three safety layers](../architecture/platform-plan.md#4-three-safety-layers).
It names what the node protects, what it trusts, and for every threat the
control, the stage that builds it and the test that proves it (§4). Every
stage row of the platform plan carries a security slice that §5 details, so a
stage's Build Record takes its security "Done when" from here. §6 is how the
node keeps up with vulnerabilities; §7 is AISecurity's place (ADR 0009). The
owner's decisions S1 to S4 of 2026-10-18 are recorded in
`docs/build-records/2026-10-18-security-plan.md`; S5, decided 2026-12-06,
in `docs/build-records/2026-12-07-s5-disk-encryption.md` (§8). Facts
about other repositories carry the revision they were read at (§10).

## 1. Highest responsibility

Funds and keys first; then the owner's privacy; then the node's availability
(AGENTS.md §1). A failed update, a hostile peer, a poisoned help page or a
misled model must never cost the node its funds or expose its keys. This is
an engineering obligation with tests, not a promise that every attack is
covered: §3 says what is assumed, §9 what is proven today, which is nothing
on a node yet.

## 2. Assets and required protection

| Asset | Where it lives | Required protection |
|---|---|---|
| The wallet seed | Shown once at wallet creation; kept by the owner off the node | Never stored readable on the node; never in a log, response, event, backup or agent context; the restore drill proves seed plus SCB suffice (FUND-02) |
| LND's channel database and channel state | LND's data volume | Never restored from a backup: an old state can lose that channel's funds; owned by LND's ID range only; copied for forensics, never for restore |
| The static channel backup (SCB) | Written off the node on every channel change | Encrypted before it leaves; a UUID-identified destination; a backup counts only once restored (FUND-01, FUND-02, FUND-04) |
| LND's macaroons, TLS key and wallet unlock | LND's volume; the control plane's secrets store | One macaroon per client with the least caveats; never on a command line, in a unit file, in git, in a log or an event (SEC-01 to SEC-03); the unlock-after-reboot question is the plan's G9 |
| bitcoind's `rpcauth` credentials; Tor's control authentication | Per-client static credentials (ADR 0005) | Per client; the private network only; `rpcwhitelist`; no password file for Tor's control port |
| The owner's sign-in, step-up secret and sessions | The control plane | Authentication fails closed (EXEC-05); step-up for every funds move; one approval store with expiry (HEAL-07) |
| The release signing key and its offline spare | CI; offline | D6 and D7; the node verifies before staging an update |
| The release set: image, container digests, settings, migrations | GitHub's registry; the node's two deployments | Signed and by digest; a tampered, partial or downgraded set is refused (UPG-07, UPG-09); the previous set kept |
| The node's data and its availability | `/var` | Limits per service (PLAT-04); crash loops page the owner (HEAL-10); disk and thermal checks; rollback never touches data |
| The owner's private data: balances, addresses, payment history, peers, chat, AI events, incidents | The control plane's store | Stays on the node; leaves only by the owner's explicit, recorded choice (assistant plan F3); secrets redacted at write time (SEC-01) |
| Agents' mandates and the ledger (stage 9) | The treasury in the control plane | Owner-signed, revocable; hash-chained; reconciled against LND; a disagreement suspends and alerts (agent payments plan §4) |

## 3. What is trusted, and what is not

**Trusted** (assumptions; a claim below rests on them and on nothing else):

- the N150's hardware and firmware, and the kernel of the signed image with
  SELinux enforcing;
- systemd and Podman as shipped in the image, as the enforcers of limits,
  ordering and isolation (ADR 0005, ADR 0007);
- the owner's authenticated account in the app, and the owner's physical
  access to the box;
- GitHub Actions as the build environment and the custody of the signing
  key (D6, D7); the upstream release signatures of Bitcoin Core, LND and Tor
  as the proof of what the images were built from;
- the control plane itself as the one authority (EXEC-04), kept small,
  tested and reviewed under REVIEW.md.

**Not trusted** (modelled as hostile, or as compromisable with limited
damage):

- everything that arrives over the network: peers, gossip, invoices and
  their memos, payment requests, onion traffic, web pages, registries'
  content before verification, and the owner's own LAN;
- what a container computes: bitcoind, LND and Tor are relied on for their
  function, but the compromise of any one is an event the design bounds
  (its own ID range, its own volume, the private network, no secret of
  another's);
- the lobby zone's helpers and the services they talk to: market-data
  sources, Telegram and Discord, the host of a cloud backup, a cloud model
  provider and Tailscale's coordination service; a helper is relied on for
  its function only, and its compromise is bounded by its own range, its own
  token and the egress proxy (ADR 0010);
- model output, retrieved text, help pages once indexed, the engine's image,
  anything an agent does, the marketplace;
- removable media, and the host of the backup destination;
- a browser session before it is authenticated, and the owner's phone as a
  source of text until the session is;
- this project's own AI sessions: the guard, the sandbox and the gate exist
  because an agent writing the code is not trusted either (AGENTS.md §7).

**Out of scope,** stated so no claim implies it: root compromise of the
host; hardware or firmware implants; a malicious owner; a compromise of
Fedora's or GitHub's supply chain that yields correctly signed, pinned
artefacts; theft of the box while it is powered on. Theft of the powered-off
box is bounded by LND's encrypted wallet and the seed being off the node;
disk encryption at rest is decided (S5, §8: LUKS sealed to the TPM) and
not yet built.

## 4. Threats, controls, owning stage and proof

Every row is **Not yet proven** until its test or drill is seen to pass in
CI or on the N150, and its stage's Build Record says so. "In place" marks
the few controls this repository already runs for its own development.

| # | Threat | Control | Stage | Proof | Status |
|---|---|---|---|---|---|
| T1 | The seed or the wallet is read from disk by another component | The seed is never stored readable; LND's volume is owned by LND's range; no secret path exists in any other container or sandbox | 4, 8 | A negative test from the Tor, engine and agent containers: the wallet path is unreadable (gap G5 for the sandbox) | Not yet proven |
| T2 | An old channel state is restored after a failure | `channel.db` is never restored; restore means seed plus SCB; the restore UI has no path to it | 5 | The restore drill on clean hardware, test network (FUND-02); a `channel.db` restore attempt refused | Not yet proven |
| T3 | RPC, gRPC or REST reachable off the node | Services bind to the private network's fixed addresses (D14); `rpcwhitelist`; inbound closed except 8333, 9735 and 443 | 2, 4 | A port scan from the LAN in the stage drill; a whitelist refusal test | Not yet proven |
| T4 | A credential reaches a log, a response, an event or an agent's context | `secrecy` types; the redaction filter at every sink: AISecurity's sensitive-data and key-filter detectors (§7); SEC-01, SEC-02 | 7, 8 | Tests that feed a macaroon, an extended private key, a seed phrase and a password through each sink | Not yet proven |
| T5 | An unauthenticated, replayed or forged API action | Authentication fails closed (EXEC-05), the clock included: a clock moved back or unreadable never revives a session or a claim code (#186 H6, `clock.rs`); every API route declares its access in one table, enforced by one check before any handler, keyed by the router's matched path, and a route or method the table does not declare is refused (EXEC-02, B0.4, `access.rs`); step-up and one approval store with expiry and the instance hash (HEAL-07; assistant plan A4); origin checks; constant-time comparison (EXEC-07) | 7 | The register's tripwires as tests; a replay test | Not yet proven |
| T6 | An external value reaches a shell or a command line | No shell anywhere; argv only; a closed action enum; no credential on a command line (EXEC-01, ADR 0005) | 7 | The AI-01 probe class rewritten for the new executor; `cargo mutants` on the refusal paths | Not yet proven |
| T7 | A tampered, partial or downgraded update | The signature is verified before staging; sets by digest; a set with a missing part refuses to start; downgrade refused (UPG-07, UPG-09); migrations end automatic rollback | 6 | The stage 6 drill: a broken image, a tampered manifest, a downgrade attempt | Not yet proven |
| T8 | A malicious or vulnerable dependency or image | Every dependency and image pinned, lockfiles committed; cargo-deny; verified upstream builds; no third-party prebuilt node images (plan §4.2); the engine image by digest after the gate (ADR 0008) | all; CI | The gate on every pull request; the weekly audit and the image scan (§6, S2, S3) | In place for the control plane's crates and CI's actions since 2026-10-21: cargo-deny on pull requests and pushes to `main`, and the weekly audit (`.github/workflows/advisory-audit.yml`: cargo-deny for RustSec, `scripts/quality/osv_audit.py` for OSV's merged crates.io and GitHub Actions advisories); its runs on pull request #25 seen green on 2026-10-21; its first scheduled run is owed. The image scan waits for S3 |
| T9 | A known vulnerability stays unpatched on a node | The intake loop (§6): sources, the weekly audit, the release cadence | process | TEST-05's stale-run warning; every release's Build Record names the advisories it carries | Partly in place: the weekly audit and the gate's stale-run warning (the full gate's last step) since 2026-10-21; the release cadence applies from the first release set |
| T10 | Prompt injection through retrieved text, a peer alias, an invoice memo or a help page | Model output is data; typed intents under a grammar; templates fill from the owner's words and Rust's recommendations only; AISecurity's prompt-injection detector as a signal that holds the turn | 8 | The eval gate's injection probes (assistant plan C1); a held turn is an event | Not yet proven |
| T11 | The assistant or an agent gains authority | The sandbox boundary (G5); no key, macaroon or signing in any sandbox; one executor; every funds move through the approval store; the emergency stop cancels in-flight calls (AI-01 to AI-03) | 8, 9 | The sandbox boundary tests; the stop tests | Not yet proven |
| T12 | An agent or the assistant reaches cloud metadata, the LAN or an arbitrary host | Egress denied by default; an allow-list per mandate; every fetch in the control plane refuses 169.254.0.0/16, the RFC 1918 ranges and loopback except its own API; no URL shorteners, no open resolvers (baseline; the owner's note of 2026-10-12) | 8, 9 | Network tests from inside the sandbox; a fetch-to-metadata test | Not yet proven |
| T13 | A test acts on a real system | `safe-run.sh`; regtest and signet; tests behind an egress allow-list with dry-run execution; no mainnet amount before D4 and the plan's §6 | all | The gate runs inside `safe-run.sh`; a test that reaches the network fails | Partly in place: `safe-run.sh` and the sandbox exist |
| T14 | The brake needs a password, or the owner is locked out | The emergency stop needs no password and resume needs step-up (AI-03); recovery from a failed update without a shell (G8, UPG-03) | 6, 8 | The stop tests; the rollback drill ends in the UI | Not yet proven |
| T15 | A crash loop, resource exhaustion or a full disk | Limits in the units (PLAT-04); crash-loop paging (HEAL-10); disk and thermal checks; bounded restarts (ADR 0005). The control plane's listeners (#232, 2026-12-19): at most 256 open connections on ports 80 and 443 together and 32 from one address, a 30-second request-body deadline, `LimitNOFILE=4096` in its unit, and every refused connection and failed accept counted on the owner's signed-in page (`serve.rs`; `tests/conn_cap.rs`; [record](../build-records/2026-12-19-conn-cap.md)). Residual: a device that uses many addresses on the home network can still fill the 256 places while it holds them | 2 | Induced faults in the stage 2 drill | Not yet proven (the listener's part: tested, and a recorded run of the real binary) |
| T16 | The backup destination is compromised or lost | The SCB is encrypted before it leaves; a UUID-identified destination; the last success shown; a missing backup alarms | 5 | The restore drill; a stale-backup alarm test | Not yet proven |
| T17 | Tor's control port or onion keys are abused | Control-port authentication without a password file; onion keys in Tor's range only; LND reaches Tor on the private network | 3 | The stage 3 drill: unauthenticated control refused; keys unreadable from other containers | Not yet proven |
| T18 | A detector or control stops working silently | Absence alarms: heartbeats and last-success times; security health in the status API; the assistant degraded when a detector is missing | 7, 8 | A test that a detector that stops firing is a health finding | Not yet proven |
| T19 | Theft of the powered-off box | LND's wallet encrypted at rest; the seed off the node; the SCB off the node; the disk encrypted with LUKS, sealed to the TPM, with a recovery passphrase the owner keeps off the node (S5, §8; sealed to the Secure Boot state, PCR 7, owner 2026-12-07) | 1 | A VM install test with a software TPM, then the N150: an unattended reboot opens the disk; the disk in another machine does not open without the recovery passphrase | Not yet proven |
| T20 | A lobby-zone helper is compromised, or fed hostile data by a feed, a filing or a chat service | Helpers in their own ranges, read-only, no capabilities, off the core network; one egress proxy with a hostname allowlist and a request log; a typed ingest route behind a credential scoped to that route; strict schemas, size and time limits, real calendar dates; no free text into assistant-reachable stores (ADR 0010, accepted 2026-10-20; EVID-05, EXEC-07, AI-02) | 5, 8 | A test that a helper has no route to the core network; a valid credential refused on another route; a forced-stale feed shown stale; a hostile-feed test set | Not yet proven |
| T21 | A chat channel leaks content or is used to command the node | Notify only; no balances, addresses or payment details in a message; buttons open the app, where the server's checks and step-up apply; an alert counts only when delivered; delivery through Tor by default (ADR 0010, accepted 2026-10-20; HEAL-09, EXEC-04) | 7, 8 | A test that no message template contains an amount or an address; a button action without a session refused; the delivery-confirmation test | Not yet proven |
| T22 | The egress allowlist is widened or bypassed | The allowlist ships in a release set or changes only on the owner's step-up; host firewall rules per fixed address allow nothing but the proxy; every request is logged and the log is reviewed in the weekly audit (ADR 0010, accepted 2026-10-20) | 5, 8 | From a helper, a direct connection and a host not on the list are refused; a change without step-up is refused | Not yet proven |
| T23 | A remote path or the expert shell is abused | No terminal in the web UI; Diagnostics as typed read-only actions; SSH key-only, off by default, enabled behind step-up for a window that ends on its own, reachable only over Tailscale or a Tor onion service; an unprivileged account that cannot reach the secrets store, the container runtime or the root helper; each session is an event and an alert; a network identity never replaces sign-in (ADR 0011, accepted 2026-10-20; EXEC-04, EXEC-07, EXEC-08) | 8 (Diagnostics); later (remote paths) | The window expires on its own; the account cannot read a secret file or reach the helper's socket; a login alerts the owner; the port is closed outside the window | Not yet proven |
| T24 | Private node data reaches a cloud model, or the report card re-identifies the node | Three lanes by data class; the report card is a typed, versioned structure with no identifier or absolute amount, channels relabelled in every report; opt-in per lane; every send through the AI relay and recorded first with the exact payload; external answers are typed suggestions bounds-checked by Rust and approved by the owner; a provider's terms read before it is enabled (ADR 0012, accepted 2026-10-20; AI-02, F3) | 8 | A CI test that a serialized fixture card contains nothing shaped like a public key, transaction ID, address or large amount; the relay has no route to the core; a send without an event is impossible | Not yet proven |
| T25 | A service image holds more than its program, or its contents drift from the audit (only if ADR 0013's experiment keeps) | Nix-built images from nothing, contents listed by `nix path-info -r` and refused if they hold a shell, package manager, coreutils or curl; nixpkgs pinned by commit; images by digest in the release set (ADR 0013) | 2 (the experiment) | The contents check; repeatable builds measured on two machines | Not yet proven; ADR 0013 accepts the experiment only |
| T26 | A runbook acts outside its tier, loops, or an unknown runbook runs | Runbooks compiled into the image as typed values over a closed action enum; tier 4 effects not expressible; attempts recorded before acting, budgeted and escalated; the healing loop holds read-only credentials only; the assistant proposes typed intents only (ADR 0014, accepted 2026-10-20; HEAL-01 to HEAL-04, HEAL-08, EXEC-01) | 2, 7 | A table test of every runbook against the image's unit names; each runbook against its induced fault before a set ships; `cargo mutants` on the refusal paths; a test that the budget holds across a restart | Not yet proven |
| T27 | An algorithm the node or its owner's funds rely on is weakened or broken: the node's certificate authority and sign-in (`control-plane/crates/rikuri-control/src/tls.rs`: ECDSA P-384 for every CA and server key made since 2026-12-08; a CA made before then stays P-256 until the owner replaces it, its new server certificates P-384), the household's node keys (ECDSA P-384, `node_key.rs`, household task 2; removed with rework task W3, household-https-plan.md §11 R9, 2026-12-22: the daemon makes and reads none) and the node join (`join.rs`, household task 3: ECDH P-384 for the exchange, SHA-384 for the commitment and transcript, HKDF-SHA-384 for the 6-digit check and the keys, HMAC-SHA-384 for the code proofs), the image signature (cosign), Tor's onion keys (Ed25519), Bitcoin's own signatures (secp256k1), and public keys the owner exposes (a Taproot output shows its key when received; a reused address, a shared xpub or PSBT shows keys before coins move) | An inventory of every algorithm the node uses, each with its owner (ours, Tor's, Bitcoin's) and how it is replaced; the CA and its certificates on P-384 (new identities since 2026-12-08, `docs/build-records/2026-12-08-ca-p384.md`; switching an existing node's P-256 CA is the owner's open choice), and the image-signing key (P-256, both `image/rootfs/usr/share/rikuri/signing/*.pub`) moved if the node's verifier supports it; hybrid post-quantum TLS once the TLS library and browsers support it; receive addresses native SegWit (P2WPKH) by default where LND and the supported wallets allow; warnings on address reuse and xpub export; the stablecoin rail gated on the post-quantum review (D28); the household's node keys, CA and join exchange reviewed when Bitcoin's post-quantum plan lands (owner, 2026-12-11: expected January 2027, Bitcoin Optech #434); that review also answers the owner's question of 2026-12-18, whether D32's password derivation (argon2id, 256 MiB, 3 passes, household-https-plan.md §11.11 question 1) needs changing for post-quantum, for the password derivation and the sealing of the CA key as well as for the certificate signatures, each algorithm the join added named above; review triggers in §6 | 1, 4, 4b, 8 | A test that every certificate the node makes is P-384; a test that the default receive address is P2WPKH; the reuse and xpub-export warnings shown; the inventory checked against the code by `git grep` in each release's record; each trigger disposed in a Build Record | Not yet proven |
| T28 | The household CA key leaves through a stolen or compromised node (D29: every node holds it) and is used to pose as a public site, or as a household name on the LAN | Critical name constraints in every household CA made since 2026-12-11 (`tls.rs`: DNS `local` and `localhost`; loopback, `10/8`, `172.16/12`, `192.168/16`, `169.254/16`, `::1`, `fc00::/7`, `fe80::/10`), so a client that enforces them refuses any other name; a LAN address or a configured name (`RIKURI_NAMES`) outside them is left out of the server certificate and logged, so the rest of it still verifies. Since rework task W3 (household-https-plan.md §11 R9, 2026-12-22; §11.11 question 17 (a)) no server certificate names `rikuri.local`, and a certificate an earlier build issued with it is re-issued at boot without it (`tests/no_node_key.rs`; an update over an earlier build's folder on the real binaries, `docs/build-records/2026-12-22-w3-node-key-out.md`). **Withdrawn with W3:** the node keys, the household registry and the signed node-to-node messages (household task 2, `node_key.rs`, `household.rs`, `message.rs`) and the node key's lost-key mode (`key_lost.rs`: the `503` with `x-rikuri-node-key: lost`, greenboot's acceptance of it, and `LEAVE` at the screen) are removed: the daemon makes, reads and guards no node key, so a missing or damaged one changes nothing it serves, and greenboot's required check fails on that answer as on any other wrong one. Files an earlier build wrote (`node-key.der`, `household.json`, `seen-messages.json`, `node-key-lost`) are left on disk, unread, so a rollback to that build finds them as it left them; a `LEAVE` such a build began and a power cut ended is still finished at the next boot. The row as it stood: node keys pinned for node-to-node trust: every node had its own P-384 node key, never remade by itself once a household registry existed (a lost or damaged one stopped nothing: the node served no pages, answered `503` with `x-rikuri-node-key: lost` on its plain port, said what was wrong on its screen, and greenboot's required check passed on that only when the files showed it, and the owner's way back was typing `LEAVE` at the screen: household task 3, `key_lost.rs`), and a node-to-node message was accepted only under the sender's key in the registry, from a node not removed and not still joining, addressed to this node, within 60 seconds and never seen before; the first sender was the 30-second heartbeat (household task 4: `peer_beat.rs`, removed with W2), carried over mutual TLS 1.3 in which each side was accepted only by its pinned node key (`peer_tls.rs`, `peer_link.rs`, removed with W2). Still to build: "Remove a lost node" with a password change and a household re-key (task 6). A CA made before 2026-12-11 has no constraints and cannot host or join a household (task 3) | 1 | Tests that a new CA's constraints are critical, that certificates it signs for public names, look-alikes and addresses just outside each range are refused and those inside accepted (rustls-webpki), that a configured public name is left out and the certificate still verifies for `localhost` (PR #217 review; `rikuri.local` until W3), and an OpenSSL run (`docs/build-records/2026-12-11-household-t1-name-constraints.md`); the device-class measurement (iPhone/iPad, Android, desktop browsers); no certificate names `rikuri.local`, read from the DER of a real handshake (`tests/no_node_key.rs`, W3) | Partly proven: the constraints for rustls-webpki and OpenSSL; `rikuri.local` out of the certificate (W3); no device class measured yet |
| T29 | **Withdrawn with W1 (2026-12-18, household-https-plan.md §11 R9; the node join is no longer in the daemon: the join's ALPN is refused at the handshake, its routes and page refuse as not offered, `tests/single_node.rs`).** Kept as the record of what the merged join exposed, and for R4's device join, which takes this row when it is built. The consequence it did not state (red-team H2, 2026-12-18, `redteam-pr226-b1dd713e7-glm-20261218T210129Z.md`): a relay the owner let through by confirming two different checks learned the 8-digit code offline from the host's proof (about 320 s for all 10^8 codes on one core, debug build) and could then prove it to the new node as the host, which installed the relay's own CA and password: **a full takeover of the new node**. The row as it stood: a device in the middle captures a node join (D29 P4, D31): it relays the exchange between the host and the new node to take the household CA key and the owner's password hash, or guesses the new node's code | The join protocol of the owner's option 1 (2026-12-11, `join.rs`, household task 3): a fresh ECDH P-384 exchange bound to the TLS connection's exporter value, the host's key committed before it is revealed, a 6-digit check from the exchange compared on both screens and confirmed on the host's page before the host proves the code, the 8-digit code proved by HMAC-SHA-384 keyed by the code over the whole exchange and its ECDH secret, five tries per code in all on the new node (counted before the check, under a lock), single use, ten minutes. A relay shows two different checks (the commitment leaves it one chance in a million); a relay the owner lets through by confirming two different checks learns the code from the host's proof, which a PAKE would not give it: the check is the control against a relay. Built since (task 3, draft PR #220): the transport (the join on the node's HTTPS port by ALPN `rikuri-join/1`, from the LAN only), the new node's screen (`JOIN`, its code kept only in the daemon's memory), the host's "Add a node" page behind a step-up (D31's password confirm), and the transfer: after both proofs, the household CA, `owner.json` (the password hash only) and the registry sealed with AES-256-GCM under keys from the session key; the new node refuses it when it has an owner, the CA is not a name-constrained P-384 household CA or the registry does not name it, installs it under a mark whose cut the next start forgets, and starts again under the household CA; the host lists it as pending until it says it installed it, and its page says when it cannot know (`unsure`) | 1 | Unit tests (`tests/join.rs`): equal checks and keys on an honest run; a relay with its own keys shows different checks on the two legs; a broken commitment, a tampered offer, another TLS channel, a wrong code and a reflected or foreign proof each refused; five tries in all, also under ten concurrent tries; one success out of two concurrent right tries; dead at 600 s and before it was made. Over real loopback TLS (`tests/join_host.rs`, `join_route.rs`, `join_serve.rs`, `join_move.rs`): the whole join from the host's attempt to the new node holding the host's CA and owner, each refusal before anything is written, a transfer that fails after the host wrote the new node down said as unsure. A recorded run of two real daemons through the page (Build Record, part 6) | Proven for task 3's scope in tests, hand mutants and the recorded two-daemon run; CI's mutation run is the remaining evidence on the PR |
| T30 | **Withdrawn with W2 (2026-12-18, household-https-plan.md §11 R9): the daemon runs no responder for `rikuri.local`, no election and no heartbeats; `rikuri.local` is refused as a host and an origin as any unknown name is, the heartbeats' ALPN is refused at the handshake, and the household page and API refuse as not offered (`tests/single_node.rs`; the CI VM drill's case "the claimed node does not answer rikuri.local, and resolved still runs").** It also closes red-team H3 (2026-12-18, `redteam-pr226-b1dd713e7-glm-20261218T210129Z.md`): one spoofed, unauthenticated mDNS answer withdrew the node from `rikuri.local` for 90 s, since `mdns.rs` never checked who sent a conflicting record. `rikuri.local` left the server certificate with rework task W3 (2026-12-22, `tests/no_node_key.rs`). The row as it stood: two nodes answer `rikuri.local`, or a LAN device claims it, or a device's cache still leads it to a node that gave it up (D29 P3, P8, D30); a node vouches for the owner on another node | The responder (`mdns.rs`, `responder.rs`, household task 4): a size-capped parser, three probes before publishing, a conflict or a lost tie-break withdraws and never renames (P8), a goodbye on stop, only on the links the image's allow-list names. The election (`election.rs`, `hosting.rs`, `host_loop.rs`): the earliest-joined running node heard within 90 s hosts, no take-back, a node with no owner yet never hosts, a withdrawal holds off for one silence window. The front door admitted as a host and an origin (`names.rs`, `http.rs`) only once this node's responder has probed the name three times unopposed and sent its first announcement on every allowed link, and refused again the moment a run gives the name up (a conflict or a lost tie: from inside that run, not at the loop's next tick; a stop: before the goodbye), otherwise `421` with `Connection: close`, so a stale cache gets a refusal, never another node's pages under the household's name. mDNS itself is not authenticated: a device that types `https://rikuri.local` is protected by the certificate (every node's names `rikuri.local` under the household CA, T28), not by mDNS. No sign-in across nodes (owner, 2026-12-15, after verifier I1 at `ecb6d5f`: a compromised current node with an earlier join number claimed to host in its heartbeat and had its own ticket exchanged for an owner session): no node opens an owner session on another node on any peer's word; a heartbeat's claim to host decides only which node answers the name; each node asks for the owner's password itself, and the household page links to each node's own sign-in page. Signing in once across nodes is not offered; it is redesigned in the household trust-model redo, only with the owner's password or an owner-approved, password-gated credential. Not yet: a warning on the household page when a device outside the household holds the name | 1 | Tests (`tests/mdns.rs`, `responder.rs`, `election.rs`, `peer_tls.rs`, `peer_beat.rs`, `peer_link.rs`, `hosting.rs`, `host_loop.rs`, `front_door.rs`, `front_page.rs`, `peer_sign_in.rs`) and hand mutants (`docs/build-records/2026-12-13-household-t4b-election.md`); two real daemons off the image: one answers the name, the other takes it over 87 s after the host stopped, no take-back; a peer-signed ticket-shaped request, from a node claiming to host with the earliest join number, opens no session on any sign-in path (`peer_sign_in.rs`, through the real HTTPS entry point); the CI VM drill on the image beside Fedora's resolved, NetworkManager and the link allow-list | Partly proven: in tests, hand mutants, two real daemons off the image, and on the image by the CI VM drill (a household of one; `image.yml` run 49169116705); two nodes on the image not yet, and the foreign-holder warning not built |

## 5. The security slice of every stage

Each stage ships the boundary it creates with its controls and negative
tests, and its drill proves them. The platform plan's stage table carries
the short form; this is the detail a stage's Build Record copies.

| Stage | Boundary created | Controls shipped | Negative tests | Added to the drill |
|---|---|---|---|---|
| 1 Platform | The image, the first web page, the first sign-in | Image signed in CI and verified before staging; no secret in the image (the hygiene check); SELinux enforcing; inbound closed except the node's published ports; the setup page's TLS (D10) and sign-in (D11); no shell login enabled by default (§8) | A tampered image refused; the image scanned for secrets and listening services; a wrong sign-in refused and rate-limited | The rollback drill includes a tampered update, and a power cut or a failure while an update is applied that must not roll the running image back (D22) |
| 2 Bitcoin Core | RPC and ZMQ | `rpcauth` per client; `rpcwhitelist`; RPC on the private network only; the build verified from signed checksums; the data volume owned by its range; limits in the unit | A whitelist refusal; a wrong credential refused; the port unreachable from the LAN; the unit's limits enforced | Induced faults, then a port scan from the LAN |
| 3 Tor | The control port, the onion keys | Control-port authentication without a password file; onion keys in Tor's range; no exit; LND to Tor on the private network | Unauthenticated control refused; the keys unreadable from other containers | Restart, reachability, scan |
| 4 LND | The UPS service, a root service reading a USB device, first (D22, moved from stage 1 on 2026-11-18); the wallet, the macaroons | The UPS service on loopback at most, never on the LAN, and inspected before adoption; the seed shown once and never stored readable; one macaroon per client with the least caveats, in the secrets store; TLS; wallet data in LND's range; G9 decided before mainnet | The UPS service unreachable from the LAN; a flapping or false UPS obeyed a bounded number of times; a read macaroon cannot pay; the wallet path unreadable from Tor and the engine; no macaroon in any log or event | A UPS going on battery and to low battery shuts the node down cleanly, with the cause recorded; then the plan's §6 step 1 |
| 4b Electrs and wallet connections | Electrs, the wallets that connect to it and to LND (D25) | Electrs on the private network, reached from outside only through Tor or Tailscale; LND's connection details behind step-up, one macaroon per wallet with the least caveats; reuse and xpub-export warnings (T27) | Electrs unreachable from the LAN without the owner's opt-in; connection details refused without step-up; a wallet's macaroon cannot pay beyond its caveats | A bitcoind restart with Electrs reconnecting by itself; a wallet connecting over Tor |
| 5 Backup and restore | The backup path off the node | The SCB encrypted before it leaves; a UUID destination; the stale-backup alarm; no path restores `channel.db` | The restore drill; the alarm fires on a missed backup; a `channel.db` restore refused | The restore drill on clean hardware |
| 6 Updates | The update path | Signature and digest verification; a partial set refuses to start; downgrade refused; migrations end rollback; the advisory release cadence (§6); the owner told in plain words | Tampered and downgraded sets refused; a broken set rolls back by itself | The §4.1 drill plus a tampered update |
| 6b Mempool explorer | The explorer and its database (D25) | The explorer on the private network; its database reachable only from its own backend; no outside lookups from the browser (EVID-05) | The database unreachable from the LAN and from Tor's container | A release set with an explorer upgrade rolled back |
| 7 Backend API and channel management | The API, the executor, the secrets store | One authority; authentication fails closed; step-up and one approval store; no shell and a closed action enum; the network-trust helper (EXEC-07); rate limits; the redaction filter at every sink (§7, S1's first consumer); security health in the status API; runbooks as code; Lightning guardrails with immutable safety limits | The register's EXEC and SEC tripwires; `cargo mutants` on refusal and validation paths; a replay test | The plan's §6 steps 2 and 3, plus an authentication and replay drill |
| 8 Frontend, then the assistant | The browser session, the model, the sandbox | Content security policy and session cookie flags; step-up prompts that name the exact action; the engine with no egress; the sandbox boundary (G5); the emergency stop; metadata and LAN ranges refused in every fetch; the eval gate's injection probes; `data_egress` events for anything that leaves (assistant plan B5) | G5's list; the stop tests; a fetch-to-metadata test; the eval gate | G5, and one action template end to end behind step-up |
| 9 Treasury and agent payments | Agents, mandates, payments | The agent payments plan's §4.3; detectors' signals hold payments; the "who holds what" table enforced by deployment; the ledger reconciled | Forged, replayed, revoked and expired mandates refused; a divergence suspends and alerts | That plan's drill |
| 10 Marketplace | Peers and listings | No path to LND but the treasury; signed listings and reviews; untrusted text never ingested into the assistant's stores without a reviewed feature (AI-02) | Forged and replayed items refused; a wash-trading ring scored low | That plan's drill |

Cross-cutting, from stage 1 on: the intake loop (§6), fuzzing of every
parser of untrusted input and red-team passes at the end of each stage (§6,
"Adversarial testing"), AISecurity as a pinned dependency (§7), and the
project's own controls for its AI sessions, which already run (§9).

## 6. Keeping up: the intake loop (S2, S3)

Advisories appear on their own clock, not the code's. Until 2026-10-21 every
check in CI ran on a pull request or a push to `main` and nothing was
scheduled, which is the failure the lessons register records in SEC-06 and
TEST-05 and which AISecurity fixed with a weekly workflow. The loop below is
decided (S2, S3); its CI parts for the dependencies landed on 2026-10-21
(`docs/build-records/2026-10-21-weekly-advisory-audit.md`); the image scan
waits for S3's inspection.

**Sources, and who reads them**

| Source | Covers | Read by |
|---|---|---|
| RustSec and GitHub's advisories through a merged source (OSV), per SEC-06 | The control plane's Cargo dependencies, including `security-core` and its tree | The weekly CI audit (`advisory-audit.yml`, Tuesdays 08:00 UTC and on demand): cargo-deny for RustSec, and `scripts/quality/osv_audit.py` for OSV, which merges RustSec and GitHub's advisories, over every locked crate; cargo-deny also on every pull request |
| GitHub's advisories for the actions CI uses | The build pipeline | The weekly CI audit's OSV query over every action the workflows pin, by the version its pin's comment names; an action not pinned to a commit, or without its version, is could-not-audit |
| Fedora's security advisories for the packages in the pinned base image; a scan of the built images (S3) | The OS image and the container images | The image workflow after a build, weekly on a schedule; the scanner is adopted only after the inspection AGENTS.md §2 requires (source, provenance, licence, maintenance, dependency tree, side effects) and runs in CI only, never on a node |
| Bitcoin Core's security advisories and release notes; LND's releases and security notices; Tor's announcements; Podman's and the kernel's advisories; llama.cpp's releases | The node's services | The owner's weekly loop until UPG-05's release-notes reader exists on the node |
| Cryptography and post-quantum news: Bitcoin Optech's newsletter, the bitcoin/bips repository (BIP-360, BIP-361 and their successors), Delving Bitcoin and the bitcoindev list; NIST's, the NSA's and CISA's announcements; LND's and the TLS library's post-quantum work | T27: the algorithms in the inventory | The owner's assistant's weekly watch (outside this repository, from 2026-12-08), reporting to the owner only when an item is material; disposed like the AI Security Watch notes. Triggers for a review: a BIP's status change, a Bitcoin Core release adding post-quantum signatures, an LND roadmap item for them, an agency naming a curve the node uses |
| AISecurity's own weekly audit | The detectors' tree | AISecurity's CI, emailing the owner |
| The owner's AI Security Watch notes | New attack patterns and guidance | Disposed weekly: each item becomes a rule, a backlog entry or a recorded "not for us" |

**Cadence and alarm**

- A scheduled weekly CI run of the dependency audit against the merged
  source (in place since 2026-10-21: Tuesdays 08:00 UTC and on demand, with
  exit codes that tell clean, findings and could-not-audit apart; a failed
  run emails the owner, as AISecurity's `supply-chain-weekly.yml` does, to
  the account that last changed the workflow's cron line), and of the image
  scan once S3's scanner is adopted. The full gate's last step warns, and never
  fails, when the audit's last successful run on `main` is older than eight
  days, failed, or cannot be read (TEST-05).
- **The release cadence for advisories,** an explicit and reversible owner
  setting, chosen here as the default: a critical advisory in bitcoind, LND,
  Tor, Podman, the kernel or the control plane's dependencies cuts a release
  set within 7 days; a high one within 30 days; and at least one release set
  ships each month, so the base image's security updates are never older
  than a month on a node. Each release's Build Record names the advisories it
  carries. Costs: a monthly reboot for every node (every release reboots,
  ADR 0006), and the owner's time.
- The owner's weekly loop in `BUILD-PROCEDURE.md` gained the advisory check
  on 2026-10-21; the quarterly audit stays for end-of-life dates.
- Dependency bots opening pull requests are not used: a pin would change on
  a bot's clock and each bump is a supply-chain event. Bumps are deliberate,
  weekly, with the audit's evidence in a Build Record.
- Two items from the owner's note of 2026-10-12 are requirements from today:
  every fetch tool refuses cloud metadata and LAN ranges in the control
  plane, never in a prompt (T12); tests run behind an egress allow-list with
  dry-run execution and never post, trade or pay outside a sandbox (T13).

### Adversarial testing: fuzzing and red-team passes (owner, 2026-11-30)

Review and the gate check what a change was meant to do. These two checks
look for what an attacker would do instead. Both are decided; each lands as
its own task with its own Build Record. In place: the property tests of the
first targets below (2026-12-07,
`docs/build-records/2026-12-07-proptest-first-targets.md`). Not yet: the
`cargo-fuzz` targets and their weekly workflow.

**Fuzzing.** Every parser of untrusted bytes or text gets two kinds of
check (the owner chose both):

- **Property tests in the gate.** `proptest` properties beside the parser's
  unit tests, run by the full gate's `cargo test` with a fixed case count and
  seed, so the gate stays deterministic. The properties: no panic on any
  input; bounded time and memory; invalid input refused with a typed error;
  a round trip where an encoder exists.
- **Coverage-guided fuzzing on a schedule.** `cargo-fuzz` targets in their
  own crate outside the workspace, built with a nightly toolchain pinned by
  date and used only there. A weekly scheduled workflow runs each target for
  a fixed time budget, like the advisory audit (actions pinned by commit; a
  failed run emails the owner). The workflow is never a pull request gate.
- **Every crash becomes a regression test.** Its input is committed as a
  test case and fixed by the defect-fix rule (AGENTS.md §5: red first, the
  fix in its own commit).
- **First targets, as the code stands on 2026-11-30:** the D-Bus message
  parser (`hostname::parse_message`), `restart::parse`, hostname parsing
  (`hostname.rs`), the host and origin checks (`names.rs`: `from_list`,
  `host_allowed`, `origin_allowed`), the claim code (`claim::normalize`,
  `claim::attempt`), session cookies and records (`session::cookie_value`,
  `verify_record`), the step-up action key (`stepup::normalize`), the
  password policy (`password::check_policy`), the JSON bodies the API
  already accepts (`http.rs`: `ClaimRequest`, `SignInRequest`,
  `StepUpRequest`, `PasswordChange`, `RenameRequest`), and `listen::parse`.
  Added 2026-12-19, after the red-team pass on PR #226 found a panic in it
  (issue #231): the smoke run's answer reader (`smoke::parse_answer` and
  its chunk reader), property-tested in `src/properties/smoke.rs`.
  **Each later stage adds the parsers it creates:**
  bitcoind's RPC and ZMQ replies (2), Tor's control replies (3), LND's
  replies, invoices and peer aliases (4), backup files (5), update manifests
  and release sets (6, T7), the rest of the API (7), and mandates and
  listings (9, 10). A stage's security slice is not done while a parser it added has
  neither kind of check.
- `proptest` (a dev-dependency) and `libfuzzer-sys` (the fuzz crate only)
  are new third-party dependencies. Each goes through AGENTS.md §2's adoption
  check and cargo-deny, and the owner merges it.

**Red-team passes.** An attacker model proposes concrete attacks on the code
at one commit, using this threat model. An independent reproducer then tries
each one through the real entry point or a focused test.

- **When:** at the end of each stage, before its drill closes it; before
  every release set; and on every high-risk pull request that touches funds,
  keys, authentication or the control plane's authority.
- **The attacker** is a model from a different family than the one that built
  the change. It may read the repository but holds no secret and changes
  nothing. A model with its refusals removed may be used occasionally, only
  with no tools at all, given public code checked for secrets before it is
  sent.
- **The reproducer** is independent of the attacker and of the builder. Only
  an attack it has seen work is a finding, rated Important or nit by
  REVIEW.md. Each finding becomes a red test and a defect-fix task. Refuted
  and unproven hypotheses are listed in the Build Record with their
  evidence.
- A pass is evidence for the owner. It is not a gate and grants no
  permission, and its findings start no work outside AGENTS.md §3.

## 7. AISecurity's place (S1)

- **Role: detectors signal; the platform enforces.** AISecurity's detectors
  contribute signals; systemd, Podman, the sandbox and the control plane
  enforce. The node sets the floor: a signal holds the action, fails closed
  and alarms. The app's own posture, "monitor first, block second" with the
  user's dial, does not apply on the node. This is the split Rikuri-PI
  adopted (its threat model §4: "AISecurity evaluates and translates …
  detectors only contribute signals") and the agent payments plan kept.
- **Form: a pinned Git dependency, not a vendored fork.** The control plane
  links the `security-core` crate from `/home/junc/AISecurity`'s repository
  by commit, with `default-features = false` so the `wasm-plugins` feature
  and its wasmtime engine stay out, with cargo-deny over the resulting tree,
  with the crate's own tests (`tests/cross_validation.rs`,
  `tests/integration/test_cases.json`) run in our gate, and with an absence
  alarm per detector the node uses (T18). The previous node vendored a copy
  instead (`vendor/security-core/PROVENANCE.md` at `3bbbe392`): a fork
  re-synced by hand with wasmtime stripped by hand; this design gets the same
  result without a fork. The Linux daemon, the TUI, the macOS app, the MCP
  server and the intent hook are not used on the node.
- **Dependency cost, proven before any code.** The crate pulls `reqwest`,
  `rustls`, `rusqlite` with bundled SQLite, `aes-gcm` and more
  (`crates/security-core/Cargo.toml` at `12ff2e8`). The linking task compares
  `cargo tree` of the control plane with and without the crate and needs
  cargo-deny green on the result. If the tree is too wide, the fallback is a
  `detectors` feature in AISecurity that builds the pattern modules alone, a
  change there with its own Build Record.
- **Detectors the node uses, by stage.** Stage 7: sensitive data and key
  filter, as the redaction filter at every sink (T4; the assistant plan's
  B2 and B5). Stage 8: prompt injection, holding the turn (T10); model
  verifier only if it does not duplicate AI-05's own checksum-on-load (one
  check, not two). Stage 9: command policy, agent policy and the intent
  verifier, screening agents' requests to the treasury. Not used on the node:
  package vulnerabilities and threat feeds (the intake loop runs in CI, and
  the node has no egress for feeds), the vault and the encryption module
  (the control plane's own secrets store).
- **Lockstep.** A change to a detector the node uses is a new pinned commit
  and a Build Record here, through the gate. AISecurity's weekly audit covers
  its tree. The guard files are already kept identical across the two
  repositories.
- **Readiness, read 2026-10-18 at `12ff2e8`.** The Rust core is the complete
  part: 28 modules, with cross-validation and integration tests. The
  implementation plan marks 395 items done and 45 not started, mostly macOS
  UI and Linux notifications. The macOS app is the most finished surface. For the
  Linux daemon the plan's own rows disagree: owner authentication and the
  notification channels are marked done in one phase and not started in an
  earlier one, and the end-to-end notification test is not started. None of
  the Linux daemon is needed by the node.

## 8. Open decisions

- **S5, disk encryption at rest.** **Decided 2026-12-06 (owner): A, LUKS
  sealed to the TPM** ("unattended reboots; firmware change or moved disk
  needs the recovery passphrase"), built in the installer and the image as a
  high-risk task the owner merges; record
  `docs/build-records/2026-12-07-s5-disk-encryption.md`. **The owner's
  answers, 2026-12-07:** (1a) Secure Boot on, the disk sealed to the Secure
  Boot state (PCR 7), GRUB's editor locked; (2) Secure Boot on for the N150
  (the owner turned CSM off to enable it; the runbook says keep CSM off and
  Secure Boot on); (3a) the installer shows the recovery passphrase once,
  after ERASE, and the owner types it back before the install continues;
  (4a) no usable TPM: the installer refuses and says how to turn the TPM on;
  (5a) the Raspberry Pi is decided when the Pi image is built (options then:
  a TPM module on GPIO, a passphrase at every boot, a key fetched from
  another node, none); no Pi encryption now. The owner's N150 firmware
  shows TPM 2.0, on. `swtpm` (Ubuntu's package) approved for CI's VM test,
  test only. Built in steps, each high-risk, the owner merging: first the
  installer's refusal without a TPM 2.0 or with Secure Boot off, and CI's
  install test under Secure Boot with a software TPM
  (`docs/build-records/2026-12-07-s5-installer-tpm-secure-boot.md`); then
  the install layout LUKS needs, a separate `/boot` made by the installer and
  `bootc install to-filesystem`, in the installer and the rollback drill
  (`docs/build-records/2026-12-07-s5-install-layout.md`); then
  the LUKS volume and the recovery passphrase, shown once after ERASE and
  typed back, sealed by the installer to the machine's TPM with no PCR
  (owner, 2026-12-07, option 1: the empty one-time keyslot first planned
  cannot be made with cryptsetup's command line; the rollback drill gets a
  software TPM and seals inside its VM)
  (`docs/build-records/2026-12-07-s5-luks-volume.md`); then the
  first-boot re-seal to PCR 7, which removes the installer's seal. Before the answers, still open there were:
  what the TPM checks (Secure Boot state only, or the boot chain too), Secure
  Boot on the N150, how the owner receives the recovery passphrase, a machine
  without a usable TPM, and the Raspberry Pi, which has none. Found
  2026-12-07: bootc's own `--block-setup tpm2-luks` is not the way (bootc
  recommends encryption set up outside it; a reported disk had no recovery
  key and no PCR binding), and the TPM is enrolled at the node's first boot,
  not on the stick (§10); clarified by the owner 2026-12-07 (option 1): the
  installer seals with no PCR, which no stick measurement enters, and the
  first boot re-seals to PCR 7. The options as they were put: **A. LUKS sealed to the TPM** (if the N150 has
  TPM 2.0): unattended reboots keep working; cost: a firmware change or a
  moved disk needs the recovery passphrase, and the TPM path must be drilled.
  **B. LUKS with a passphrase typed at boot:** simplest; cost: no unattended
  reboot, so an update at night waits for the owner. **C. None:** the LND
  wallet's own encryption and the seed off the node bound the loss; cost: the
  owner's data, peers and history on a stolen disk. Recommended: A where the
  hardware allows, else B; check Fedora IoT's bootc install path for both.
- **Shell access.** No SSH or console login enabled by default; whether the
  owner may enable SSH behind the app's step-up is a later choice. Decided 2026-10-20 (ADR 0011, D19): no terminal in the
  web UI; a Diagnostics page; key-only SSH, off by default, enabled behind
  step-up for a window that ends on its own, reachable only over Tailscale or
  a Tor onion service; the window one hour by default, at most 24 hours.
- **G9**, LND's wallet unlock after a reboot, stays where the platform plan
  has it.

## 9. Current evidence and limits

What runs today, for this repository's own development: the guard, the OS
sandbox and `safe-run.sh` for AI sessions; on pull requests and pushes to
`main`, gitleaks over the history, the hygiene check, ShellCheck, `cargo fmt`,
clippy, `cargo test` inside `safe-run.sh`, cargo-deny (RustSec advisories,
bans, licences, sources), the guard's tests, and the image's build and
check. Since 2026-10-21 the advisory audit is scheduled weekly (Tuesdays
08:00 UTC; seen green on its pull request, its first scheduled run owed) and
the gate warns when its last success is stale; nothing else runs on a
schedule. No node exists yet (stage 1 and B0), so
every row of §4 is Not yet proven, and the security slice of every stage is
owed by that stage. Evidence from other repositories, such as Rikuri-PI's
OpenShell receipt of 2026-09-28, supports continued qualification and proves
nothing here.

## 10. Sources (read 2026-10-18)

- This repository: `AGENTS.md` (§1, §2, §7), `REVIEW.md`,
  `.agents/workflows/BUILD-PROCEDURE.md` (risk tiers, periodic loops, release
  gate), `docs/architecture/platform-plan.md` (§4, §7, §8),
  `docs/architecture/agent-payments-and-marketplace-plan.md` (§2, §4.3),
  `docs/architecture/assistant-plan.md` (contracts B and C),
  `docs/requirements/lessons-register.md` (EXEC, SEC, UPG, TEST, AI, FUND,
  HEAL, PLAT rules and gap G5), `.github/workflows/{ci,image,claude-guard}.yml`,
  `control-plane/deny.toml`.
- Rikuri-PI: `/home/junc/Rikuri-PI/docs/security/THREAT_MODEL.md` and
  `docs/architecture/adr/0004-foundation-threat-model-assumptions.md` (the
  shape of §2 to §4 here, and the split of §7).
- AISecurity at `12ff2e8` (2026-10-05): `README.md`,
  `docs/AISECIMPLEMENTATION.md`, `.github/workflows/supply-chain-weekly.yml`,
  `SecurityCore/Cargo.toml`, `SecurityCore/crates/security-core/Cargo.toml`
  and `src/`, `SecurityCore/crates/security-linux/src/`.
- The previous repository at `3bbbe392`: `vendor/security-core/PROVENANCE.md`.
- The owner's notes: `/home/junc/Security Briefing/Oct 10, 2026.md`,
  `Oct 11, 2026.md`, `Oct 12, 2026.md` (the "worth doing this week" items;
  the PCI SSC guidance on agents and secrets, approvals, independent
  controls and the separation of data access, outside communication and
  untrusted input).

Read 2026-10-20, for T20 to T26: ADRs 0010 to 0014 (accepted the same day) and the
sources they list.

Read 2026-12-07, for S5:

- bootc, [Disk encryption (e.g. LUKS)](https://bootc.dev/bootc/bootc-filesystem-encryption.7.html)
  ("Recommendation: handle root filesystem encryption independently of
  bootc"; recovery keys, PCR choice and first-boot enrolment "better solved
  by using systemd-cryptsetup/systemd-cryptenroll directly").
- bootc issue [#421](https://github.com/bootc-dev/bootc/issues/421#issuecomment-4931195478),
  a user's report of 2026-07-10 (Fedora 44, systemd 259.7, bootc 1.16.3):
  "A single keyslot (the TPM2 enrollment); no recovery passphrase", no PCR
  binding; and [#477](https://github.com/bootc-dev/bootc/issues/477) on TPM
  enrolment inside the install container. Reports, not yet confirmed on the
  node's image.
- [systemd-cryptenroll(8)](https://freedesktop.org/software/systemd/man/latest/systemd-cryptenroll.html),
  "TPM2 PCRs and policies" and recovery keys.
