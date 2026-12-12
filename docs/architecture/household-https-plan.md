# Household HTTPS and device onboarding: a proposal (D29)

| | |
|---|---|
| **Status** | **Accepted** (owner, 2026-12-11: "build the whole household HTTPS plan as the directives list it"; D29 in the [platform plan](platform-plan.md#7-owner-decisions)). Being built task by task; §8 is the master checklist and says what is built. Sections 3 to 7 describe the design as proposed; where a later owner decision (D30, D31) differs, the decision wins |
| **Asked for by** | The owner, 2026-12-10 (top-priority directive): a design proposal, docs only, for multi-node HTTPS and device onboarding; if accepted, built before stage 1 closes |
| **Main criterion** | Ease of setup for a novice (owner: complex setup loses a novice in a second), inside AGENTS.md §1's order: security and reliability first |
| **Record** | [`docs/build-records/2026-12-11-household-https-proposal.md`](../build-records/2026-12-11-household-https-proposal.md) |

## 1. The problem in one paragraph

Today every node makes its own certificate authority (D10, `control-plane/crates/rikuri-control/src/tls.rs`). A household with two nodes therefore asks every phone and computer to install two CAs, one per node, and a third node means a third install on every device. A shared name such as `rikuri.local` cannot move between nodes either: a device that trusts only node A's CA refuses node B when B answers the same name. The owner wants one install per device for the whole household, one shared front door at `rikuri.local`, and a household that survives any one node dying for good.

## 2. The owner's choices so far (2026-12-10, quoted from the directive)

- (a) "ONE household CA, made by the first node, its key COPIED TO EVERY NODE so the household survives any node dying for good";
- (b) "NO public-domain / public-certificate option";
- (c) "rikuri.local is a shared site over all the owner's nodes, hosted by one node, with an election among running nodes when the host goes down, as in the old node".

This proposal builds on all three and costs them. Where it adds mechanism beyond them, §10 lists the addition as an open owner decision.

## 3. What the node does today (read from the tree at `615573d`)

- **The CA.** Made at first start, kept as DER in the state folder (`ca.key.der`, `ca.crt.der`); never re-made by itself; only the owner makes a new one at the node's screen (`recreate_ca`, #186 H8). ECDSA P-384 since D28; a CA made before D28 is P-256 and still used. Ten years (`CA_DAYS = 3650`). Its basic constraints are `IsCa::Ca(BasicConstraints::Unconstrained)` and it carries **no name constraints** (`ca_params()` in `tls.rs`): a device that installs it would accept a certificate it signs for any name, a bank's included.
- **The server certificate.** 397 days (`SERVER_DAYS`, under Apple's 825-day limit for private roots), re-issued 30 days before its end or when the node's names or LAN address change; it names the node's names, `127.0.0.1`, `::1` and the LAN address (`san_names`).
- **Plain HTTP.** Port 80 serves only the CA certificate and a redirect to HTTPS (`http.rs`): D10's first screen.
- **Names.** The node's name is the static hostname, changed only through systemd-hostnamed (`hostname.rs`); mDNS is systemd-resolved's own responder (`image/rootfs/usr/lib/systemd/resolved.conf.d/90-rikuri-mdns.conf`, `MulticastDNS=yes`), which answers for the hostname only. The image ships no Avahi.
- **The owner.** One account per node: argon2id of the password in `owner.json` (`owner.rs`, D11 "web sign-in only"), claimed with a 10-character console code (`claim.rs`: 31 symbols, about 49.6 bits, 24 hours, retired after 20 wrong tries).
- **Sessions.** An `HttpOnly`, `Secure`, `SameSite=Strict` cookie; a session record admits a caller only if its issuer is this node's instance id (`session.rs`): a session made by one node opens nothing on another.
- **Peers.** Every LAN client is untrusted for the API (`trust.rs`, EXEC-02); nothing on the node talks to another node yet. The lessons register's gap G10 asks for "signed messages with forged- and replayed-message tests (EXEC-07)" if the nodes ever exchange anything.

## 4. What the old node did (read-only, `~/ref/old-rikurinode` at `f1fa8c3`)

| What | Where | Verdict |
|---|---|---|
| A controller dashboard at `rikuri.local` over plain HTTP, port 80 and 5174; each node's own dashboard at `<host>.local` | `nginx-rikuri.conf` lines 9-10 (`listen 80; server_name rikuri.local;`); `CLAUDE.md` line 150 | **Keep** the idea: one front door plus each node's own page. **Wrong:** plain HTTP, so the password crossed the LAN in the clear |
| Pairing: the controller makes a code, the owner types it on the new node, the node receives a shared HMAC-SHA256 secret; 5-minute codes; 10 wrong claims lock pairing for 5 minutes | `control-plane/src/pairing.rs` lines 1-29; `docs/knowledge/rikuri/multi-node-management.md` lines 62-77 | **Keep:** a short, expiring, rate-limited code typed by the owner. **Wrong:** the code is three `gen_range(100..1000)` groups (`pairing.rs` lines 197-199, about 29 bits) while the knowledge doc says "6-character alphanumeric" (line 66): the doc drifted from the code; the shared secret travelled over plain HTTP, so anyone watching the LAN could take it; one symmetric secret per node held by the controller means the controller can impersonate every node |
| Heartbeats every 30 seconds; a node silent for 2 minutes marked offline | `multi-node-management.md` lines 82-107 | **Keep:** absence of success is watched (AGENTS.md design rules) |
| The election: a node with no live leader in its **own** registry names itself leader. Priority is a config number plus uptime plus a bonus decided by the IP's text prefix | `control-plane/src/bin/node_watchdog.rs` lines 681-714 (priority), 716-800 (loop) | **Wrong:** the peer comparison was never written: "For now, this node always self-nominates ... Future: compare against peers" (lines 764-770), and after winning, "Future: start aggregate dashboard, publish mDNS" (line 779). Every node elected itself. The prefix test `starts_with("172.")` takes all of 172/8 for private, not 172.16/12 |
| The `rikuri.local` name: every node runs `avahi-publish-address -R rikuri.local <its IP>` at boot, unconditionally | `scripts/announce-mdns.sh` line 44, started by `systemd/rikuri-mdns.service` | **Wrong:** two nodes both claim the name; mDNS conflict resolution (RFC 6762 §9) makes one lose. `CLAUDE.md` line 150 says the name "follows the elected leader", which the code never did: runtime truth over declared truth |
| The new-node pairing screen sends the user to `http://rikuri.local:5174` | `dashboard/frontend/src/components/PairNodeModal.tsx` line 144 | **Keep:** pairing starts from the front door. **Wrong:** a port number and plain HTTP in a novice's path |

## 5. The proposal

### P1. One household CA, constrained to the household's names

- The first node makes the household CA at first start, as today (P-384, D28). Every later node receives a copy of the CA key and certificate when it joins (P4), so any surviving node can issue certificates after any other node is gone: choice (a).
- **New: name constraints in the CA certificate itself** (RFC 5280 §4.2.1.10), marked critical: permitted DNS subtree `local`, and permitted IP subtrees for loopback and the private ranges a household uses (`127.0.0.0/8`, `10.0.0.0/8`, `172.16.0.0/12`, `192.168.0.0/16`, `169.254.0.0/16`, `::1/128`, `fc00::/7`, `fe80::/10`). A certificate it signs for any other name is refused by a device that enforces them. Without the IP subtrees, IP names would be unconstrained, because a DNS-only constraint does not limit other name types. rcgen, already in the lock at 0.14.10, writes them (`CertificateParams::name_constraints`, `GeneralSubtree::DnsName`/`IpAddress`): no new dependency.
- The constraints go on the root because every node holds the root's key: an intermediate with constraints would protect nothing, since a thief with the root key mints a fresh, unconstrained intermediate.
- **What is proven and what is not.** RFC 5280 (§6.2) lets a verifier ignore extensions in a self-signed trust anchor. Chrome enforces constraints in roots the user added since Chrome 112; the change says this "matches what the platform verifiers were doing on Mac and Windows" (Chromium commit `d98bb87`, 2023-02-17, which also added a temporary opt-out, the enterprise policy `EnforceLocalAnchorConstraintsEnabled`). Firefox refused a violating certificate in a published third-party test (2023). **iPhone/iPad and Android are not yet proven.** Before anyone relies on the constraints, a three-case measurement runs on each device class the install guide names: a certificate inside the constraints (must load), a DNS name outside (must be refused), an IP outside (must be refused). A class that ignores them is reported to the owner with the remaining risk in plain words; it does not silently pass.

### P2. One certificate install covers `<name>.local` and `rikuri.local` from the start

- Every node's server certificate names `<name>.local`, `rikuri.local`, the node's LAN address and loopback, from its first certificate on (the first node also `rikurisetup.local` while it is being set up, as today). A device that installed the household CA once trusts every node under every name; moving `rikuri.local` (P8) needs no re-issue and no re-install.
- A node that is not the host never receives requests for `rikuri.local`, because mDNS does not point there; carrying the name costs nothing.

### P3. `rikuri.local`: the household's front door

- Served by the host node (P8) with the same control plane binary; what it shows: the household's nodes and their health (from the heartbeats of P5), "Add a node", "Add a phone or computer", "Remove a lost node", and a link to each node's own pages at `<name>.local`. Each node keeps its own pages; `rikuri.local` does not proxy them in this proposal (a proxy is a later option: one address for everything, at the cost of one node relaying every request with the owner's authority).
- **One owner, one password.** The owner's argon2id hash is copied to every node at join and on every password change (over P5's channel), so the same password works at every address. D11 stands: web sign-in only, no Linux credential.
- **Sessions stay per site** (an issuer check, as today). Moving from `rikuri.local` to a node's page would ask for the password again; to spare that, the link from `rikuri.local` to a node carries a one-time ticket: signed with the host's node key, valid 60 seconds, single use, naming the target node, which the target exchanges for its own session. Cost: one more signed message type with replay tests.

### P4. Adding a node with a short code

Recommended flow (the node never needs its own CA, and no device installs anything for it):

1. The new node is installed from the same stick. Its first page, at `http://rikurisetup.local` or its address, asks one question before it makes any CA: **"Start a new household"** (today's flow: it makes the household CA) or **"Join my household"**.
2. "Join" shows: open `rikuri.local` on a phone or computer that is already signed in, choose **Add a node**, and type the code shown on this node's screen (its console, as the claim code is today: proof that the person stands at the machine).
3. On `rikuri.local` (already trusted HTTPS), the owner types that code. The host finds the new node on the LAN (mDNS) and opens a TLS connection to it.
4. **Both sides prove they know the code without sending it**, bound to that TLS connection, so a device in the middle learns nothing it can use: a password-authenticated key exchange (PAKE, for example CPace or SPAKE2) keyed by the code. Only after both sides agree does the host send the household CA key and certificate, the owner's password hash, the node registry and its node key; the new node sends its own node key back.
5. The new node issues its server certificate from the household CA, takes the next free name (`rikuri02` and so on, as stage 1's naming already numbers), and the owner's browser opens `https://rikuri02.local` with no warning and no install.

Limits on the code: shown only on the new node's console, 10 minutes, single use, retired after 5 wrong tries (counted on the new node, which an attacker cannot reset by restarting the host).

The owner's words were "adding a node with a short code from rikuri.local". The flow above has the code shown on the **new node** and typed **at `rikuri.local`**, because the other direction (shown at `rikuri.local`, typed into the new node's page) types it over plain HTTP before that page can be trusted. Question 4 in §10 asks which the owner meant.

### P5. How nodes trust each other

- Every node makes its own **node key** (P-384) at first start. At join, each side records the other's public key: the **household registry** lists every node's UUID, name, node key, join number, and whether it was removed (and, since household task 3, whether it is still joining: pending until the new node says it installed the household). It is copied to every node.
- Node-to-node calls run over mutual TLS where a peer is accepted **by its pinned node key from the registry**, never merely because the household CA signed its certificate, since every node holds that key. Every message is signed, carries a time and a nonce, and is refused if replayed or older than a window (G10, EXEC-07, with forged- and replayed-message tests).
- Heartbeats: every 30 seconds, signed; a node silent for 90 seconds is shown offline, with its last-seen time (the old node's 2 minutes, slightly shorter so failover is quicker).

### P6. Adding a phone or computer: QR code plus code

1. On a signed-in device (any address), the owner chooses **Add a phone or computer**. The page shows a **QR code** and an **8-digit code**.
2. The QR code holds only an address, no secret: `http://<the node's LAN address>/add` (an address, not a name, because many Android browsers do not resolve `.local`; the stage 1 row already shows the address as the way in). A device without a camera types the same address, shown beside the QR code.
3. The new device opens that plain-HTTP page. It detects the operating system and browser and lands on that combination's CA steps, with a picker to override (the owner's directive of 2026-12-10 for the certificate page). The CA file downloads from the same page.
4. When the CA is installed, the page moves to `https://<same address>/add` and asks for the 8 digits. Typed there, over trusted HTTPS, the code is never seen on the network. The signed-in device shows "a new device asked to join: allow?" with the device's browser and OS, and the new device gets a session. The owner never types the password on a phone held up in front of the node.
5. The code: 8 digits (about 26.6 bits), 10 minutes, single use, void after 5 wrong tries, and only useful together with the owner's "allow" on the signed-in device.

### P7. Plain HTTP on every node, and the `https://` dead end

- Every node answers `http://<name>.local`, `http://rikuri.local` (on the host) and `http://<address>` with the "install this household's CA" page, then redirects to HTTPS: today's plain router, grown into the onboarding page of P6. The node never sends HSTS, so plain HTTP keeps working for the next new device.
- **The dead end.** A device without the CA that is sent to an `https://` address sees the browser's certificate warning, which the node cannot change or explain. So every link, QR code and runbook step the owner is given begins with `http://`, and the install guide says once, in plain words: "type `http://`, not `https://`, the first time on a new device". D10's fallback of accepting the warning once stays available but is not the recommended path.
- Chrome 154 (October 2026) asks before plain HTTP by default, but its adoption guide says non-unique hostnames and local IP addresses "will also not show warnings". Firefox's and Safari's HTTPS-only or HTTPS-first modes on `.local` and private addresses are **not yet proven**; the device measurement of P1 includes them.

### P8. The election, and how `rikuri.local` moves without a conflict

- **The rule:** the host keeps `rikuri.local` while it is alive. When the registry shows no live host for 90 seconds, the live node with the **lowest join number** (the first node is 1) takes it. A host that comes back does not take the name back by itself (no flapping); the owner can move it at `rikuri.local`. Every node computes the same answer from the same signed heartbeats, so no voting protocol is needed.
- **Taking the name** follows mDNS's own rules (RFC 6762): the node probes for `rikuri.local` first (§8: three probes 250 ms apart) and publishes only if nobody answers. If two nodes on a split network both decide to take it, mDNS's tie-break (§8.2) leaves one; the loser must stop using the name (§9) and **withdraws**: it never renames itself to `rikuri-2.local`, as a responder that renames on conflict would (Avahi does so for its own host name; to be checked in P8's experiment). A node that gives up the name on a clean shutdown sends a goodbye (TTL 0) so devices forget it at once.
- **How long a failover takes:** up to 90 seconds to notice, then the devices' cached answer for the old address, which RFC 6762 §10 sets at 120 seconds for host records and which a goodbye cannot clear when the old host simply died. So about 3 to 4 minutes after a crash; seconds after a clean shutdown. After a move, the devices' sessions at `rikuri.local` belonged to the old host: the owner signs in once more (P3).
- **The mechanism needs a choice.** systemd-resolved cannot publish a second name beside the hostname (systemd issue #34852, "Add support for publishing additional hostnames with mDNS", still open on 2026-12-11). Two ways:
  - **A. Avahi**, Fedora's mDNS daemon, publishes `rikuri.local` with one call. Costs: a new OS package and a second mDNS responder beside resolved, which both want UDP 5353, so resolved's mDNS would move to resolving only and Avahi would also answer the hostname; the interface allow-list work (`rikuri-mdns-links`, PLAT-01) moves to Avahi's configuration; Avahi's conflict behaviour must be checked against the "withdraw, never rename" rule.
  - **B. The control plane answers mDNS for exactly one name itself**: a small responder on the node's LAN for `rikuri.local`'s address records only. Costs: network-facing parsing code of our own (fuzzed, size-capped), and a measurement that it can share UDP 5353 with resolved on the image.
  - Recommended: an experiment on the image that tries B first and answers keep, simplify or drop; A if B cannot share the port. Either way a new OS package or a new network-facing component is the owner's call.

### P9. A stolen or lost node

**What a thief could get.** The disk is encrypted and sealed to the node's TPM (T19, S5), so a stolen node boots on its own hardware and its data opens there; there is no shell (D11) and no SSH by default. Getting the CA key out therefore means breaking into the running control plane or the TPM. If a thief does:

1. They can make certificates the household's devices accept, for any `.local` name and private address (not for public sites, where P1's constraints are enforced). To use them they must be on the household's network: a fake `rikuri.local` could collect the owner's password.
2. They cannot pose as the stolen node to the other nodes once it is removed, because nodes trust each other by pinned node keys (P5), not by the CA.
3. The CA key opens no funds: the LND seed never leaves its node; payments need the owner's password and a step-up (stage 7).

**Without name constraints** a stolen CA key could intercept every website on every household device: the biggest risk this design adds, which is why P1's constraints and their measurement on each device class are conditions of the design, not options.

**"Remove a lost node"** at `rikuri.local` (a step-up action):

1. Every node marks it removed in the registry and refuses its node key from then on.
2. The owner sets a new password (its hash may have left with the node).
3. **Re-key the household (recommended after a theft, optional after a disk failure):** a surviving node makes a new household CA; every node re-issues its certificate from it; every device installs the new CA and removes the old one, with the same per-device steps. A private root cannot be revoked by the browsers: only removing it from each device ends its trust. Cost: one install per device again.

### P10. How it fits D10, D11, D28 and today's installs

- **D10:** option A changes from one CA per node to one CA per household; option C (the owner's own domain) is withdrawn by choice (b). Both become dated clarifications of D10's row when the owner accepts this; D10's text is not rewritten.
- **D11:** unchanged: web sign-in only, one owner. The owner's hash is copied between nodes; no Linux account is made.
- **D28:** the household CA, the server certificates and the node keys are P-384. A node whose CA is P-256 (made before D28) or has no name constraints cannot join or host a household; it keeps working alone as D28's clarification says.
- **Today's installs** are all tests (owner, 2026-12-10), so no migration is built: a test node is reinstalled to get a constrained household CA. One node alone is a household of one and the host of `rikuri.local`.

## 6. The alternatives and their costs

| | What | Costs |
|---|---|---|
| **A (recommended, the owner's choice (a))** | One household CA, key on every node, name-constrained, nodes pinned by node keys | A stolen node can carry the CA key: LAN-only interception of household names until the household re-keys; constraints unproven on iPhone and Android until measured |
| B | One household CA whose key stays on the first node; later nodes send it a signing request and renew through it | A stolen later node carries no CA key; but if the first node dies for good, no node can renew, and within 397 days every certificate expires: the household re-keys and every device installs again. Against choice (a) |
| C | Today's D10: one CA per node | One install per node per device; `rikuri.local` cannot move between nodes without a warning. Against choices (a) and (c) |
| D | A public domain and public certificates | Against choice (b): a domain, a DNS provider's key, the internet, names in public certificate logs |

## 7. The security slice (proposed; added to the threat model on acceptance)

- **T28** The household CA key leaves through a stolen or compromised node. Control: name constraints in the root; node keys pinned for node-to-node trust; "Remove a lost node" with a password change and a household re-key. Test: a certificate outside the constraints refused by each device class; a removed node's key refused by every node.
- **T29** A device in the middle captures a node join or a device join. Control: the PAKE bound to the TLS connection for nodes; the device code typed only over trusted HTTPS plus the owner's "allow". Test: a man-in-the-middle join fails and learns nothing; a replayed join refused; the wrong-try limits hold under concurrent requests.
- **T30** Two nodes claim `rikuri.local`, or a LAN device claims it. Control: probe before publishing, withdraw on conflict, never rename; the household page shows which node holds the name. Test: two hosts on one network end with one; a foreign responder claiming the name leaves the household page warning, not silently serving another machine. mDNS itself is not authenticated; a device that types `https://rikuri.local` is protected by the certificate, not by mDNS.

## 8. The work, in order, before stage 1 closes (the master checklist)

The owner's standing rule (2026-12-11) for every remaining rikurinode task: (a) no stub, placeholder, "for now" or "future" code path ships: a part not built is not offered, and the code refuses rather than pretends; (b) no doc, page or Build Record claims behaviour the running code does not show; each claim is proven by a test or a recorded run; (c) every failure path is visible (logged and shown to the owner, or refused) and tested; (d) red tests first, mutation-checked, and every task ends with the smoke run or a recorded run against the real daemon; (e) this list is the master checklist: every PR updates its item's status (not started / in PR #N / merged, with evidence), and a task is done only when its "Done when" is proven. One PR per task, in this order; each is high-risk and the owner merges it; the next starts only after the previous one is merged (owner directives, 2026-12-11).

| # | Task | Status |
|---|---|---|
| 1 | The household CA's name constraints and `rikuri.local` in every certificate (P1, P2) | **Merged** (PR #217, 2026-12-11; record [`2026-12-11-household-t1-name-constraints.md`](../build-records/2026-12-11-household-t1-name-constraints.md)). Proven for rustls-webpki and OpenSSL; a LAN address or configured name outside the constraints is left out of the certificate and logged; a CA made before it keeps no constraints |
| 1b | The device-class measurement of the constraints (P1): iPhone/iPad, Android, and the desktop browsers, three cases each | Not started: an experiment that needs the owner's devices |
| 2 | The node key, the household registry and signed node-to-node messages (P5) | **Merged** (PR #218, 2026-12-11, merge commit `30d5690`; verifier round 2 PASS, CI's full gate and changed-lines mutation run green on the merged head; record [`2026-12-11-household-t2-node-key.md`](../build-records/2026-12-11-household-t2-node-key.md)). The node key made at the first start and never remade by itself once a registry exists (a run of the real daemon); the registry read only whole and consistent; a message accepted only under the sender's pinned key, addressed to this node, within 60 seconds, never seen before (across a restart too), each refusal tested. Not in this task: the transport between nodes (mutual TLS with the peer accepted by its pinned key) and the 30-second heartbeats, which come with the first tasks that send messages (the transport with the join, task 3; the heartbeats with the election, task 4), since no second node exists before them |
| 3 | "Start a new household" or "Join", and the join protocol: an 8-digit code typed into `rikuri.local`, a 6-digit check compared on both screens, the password confirmed (P4, D31) | **Merged** (PR #220, 2026-12-12T16:34:11Z, merge commit `8bd448e`; verifier round 2 PASS at `a65c748`, CI's full gate and changed-line mutants green there). Earlier status, as it stood before the merge: In PR #220 (branch `household/t3-join`), ready for the owner's merge. Built: the join protocol (`join.rs`, the owner's option 1 of 2026-12-11), its wire format and TLS channel value (`join_wire.rs`), the drivers over one connection (`join_link.rs`), the new node's join desk (`join_desk.rs`: a code armed from its screen over a local socket, kept only in memory), the join reaching the daemon on its HTTPS port by ALPN from the LAN only, and the screen's "type JOIN" with its code, check and outcome (the owner's answers 1a and 2A of 2026-12-11, in §10), and the host's side: its join attempt (`join_host.rs`) and the API for adding a node behind a step-up (`POST`/`GET /api/household/join`, `POST /api/household/join/answer`), and the "Add a node" page (`/add-node`, linked from each signed-in node's own page: address, 8-digit code, password, the 6-digit check compared and answered), proven in tests (over real loopback TLS; Playwright at four widths), runs of the real binary (two daemons through the page in a browser) and hand mutants (record [`2026-12-11-household-t3-join.md`](../build-records/2026-12-11-household-t3-join.md)). Before the first registry is written: a node with an owner arms no join code and takes no join (refused by the daemon itself), and a lost or damaged node key no longer stops the daemon: it answers `503` with `x-rikuri-node-key: lost` on the plain port, its screen says what is wrong, and greenboot's required check passes on exactly that when the files show it (a run of the real binary); the owner recovers at the screen by typing `LEAVE` (the owner's answer 1a, 2026-12-11): the node forgets its state folder (household, CA, owner) and starts over as a new unclaimed node, to be added again with "Add a node", and a leave cut short is finished by the next start; a node in no household makes a new key for a damaged one and logs it (2a, the conductor's recommendation taken while the owner had not answered; the owner may change it) (runs of the real binary, record part 5b's recovery). Built for the transfer: its sealed channel and the new node's hello with the host's admission (`join_transfer.rs`, `join_hello.rs`), and the registry's format 2 with the host's write of the new node as pending and its mark once installed (`household::add_pending`, `mark_joined`), and the `Household` and `Installed` messages with the new node's checks before it writes (`join_household.rs`: it refuses a household when it has an owner, the CA is not a P-384, name-constrained household CA, the registry does not list it as itself, or the name or the hash is wrong), the new node's install under a mark whose cut the next start forgets, and the transfer drivers that run all of it over one connection (`join_household::install`, `host_transfer`, `joiner_transfer`). The new node's side is wired (tests over real loopback TLS, hand mutants): its join desk receives and installs the household on the join connection, a second host meanwhile is refused as busy, it takes its household name as its hostname through systemd-hostnamed (a name it cannot take is shown on its screen and logged), and the daemon then starts again under the household's CA. The host's side is wired too (part 5c (b)): after a proven code the "Add a node" page's attempt reads this node's own name, key and id (refused in words without them, or under the setup name), sends the household on the join connection, and the page says the node was added under its name, or not added and why, or, when the household was sent but the new node never said it installed it, that this node cannot tell and lists it as still joining (tests over real loopback TLS, Playwright, hand mutants). A whole join is recorded through the real entry point (part 6): two real daemons through the "Add a node" page in a browser, after which the new node serves HTTPS that verifies under the host's CA and not its old one. Verifier round 2 PASS at `a65c748` with CI's full gate and changed-line mutants green there; waiting for the owner's merge |
| 3b | The setup screen is what the node's monitor shows by itself, no Ctrl+Alt+F2 (owner directive 11, 2026-12-11, done as its own task right after task 3) | In PR #221 (ready for review, verifier round 2 PASS and CI green at `9c73e0e`, waiting for the owner's merge; branch `image/setup-screen-tty1`; record [`2026-12-12-setup-screen-tty1.md`](../build-records/2026-12-12-setup-screen-tty1.md)). The claim screen moves to tty1, every login on tty1 and tty2 is masked, the installer's last message says the screen then shows everything needed, and no page, message or runbook names a console switch; not yet in it: the screen's `rikurisetup.local` line and the node key's fingerprint, which the directive's one page also lists |
| 4 | The mDNS experiment, then the election (earliest-joined running node hosts; takeover within about 2 minutes; no take-back; LAN only) and the host serving `rikuri.local`, the page reloading itself (P8, P3, D30) | Not started |
| 5 | "Add a phone or computer" (P6, D31) together with the complete CA install-and-trust instructions (owner directives of 2026-12-10 and 2026-12-11) | Not started |
| 6 | "Remove a lost node" and the household re-key (P9) | Not started |

Stage 1's row in the platform plan and the threat model's §5 then gain the household slice, and the stage 1 drill gains one case: with two nodes, the host is powered off and `rikuri.local` moves to the other, with the cause recorded.

## 9. Sources (read 2026-12-11)

The RFCs were fetched as text and the cited sections read; the GitHub items through GitHub's API; the rest from search results' page text, as noted.

- RFC 5280, §4.2.1.10 Name Constraints, and §6.2 on trust anchors ("free to process or ignore such information"): <https://www.rfc-editor.org/rfc/rfc5280>.
- RFC 6762 (Multicast DNS), §8 probing, §8.2 tie-breaking, §9 conflict resolution, §10 TTLs and goodbye packets: <https://www.rfc-editor.org/rfc/rfc6762>.
- Chromium commit d98bb87, "Enable anchor constraints enforcement on user added roots", 2023-02-17 ("matches what the platform verifiers were doing on Mac and Windows"): <https://github.com/chromium/chromium/commit/d98bb87b118a89e74687281c3127da6028c26423>.
- Chrome Enterprise policy `EnforceLocalAnchorConstraintsEnabled` (its title only: "whether the built-in certificate verifier will enforce constraints encoded into trust anchors loaded from the platform trust store"): <https://chromeenterprise.google/policies/enforce-local-anchor-constraints-enabled/>.
- R. Alexander, "Name Constrain't on Chrome", 2023-04-01 (Firefox refused, Chrome 112 began enforcing; a third-party test, not run here): <https://alexsci.com/blog/name-non-constraint/>.
- systemd issue #34852, "Add support for publishing additional hostnames with mDNS" (open, read through GitHub's API on 2026-12-11): <https://github.com/systemd/systemd/issues/34852>.
- Chromium, "Adapting your website for Chrome's Ask-before-HTTP warning" (Chrome 154; non-unique hostnames and local IP addresses not warned): <https://chromium.googlesource.com/chromium/src/+/main/docs/security/ask-before-http/ask-before-http-adoption-guide.md>.
- Google, "HTTPS by default", 2025-10-28: <https://blog.google/security/https-by-defau/>.

Nothing above was run on a device; the measurements of P1 and P7 and the experiment of P8 are what would prove it.

## 10. Open owner decisions

**Answered 2026-12-11** by the owner's directives (relayed by the Hermes conductor; the household task 1 record quotes them): 1, design A accepted ("build the whole household HTTPS plan"); 2, the name constraints are built (task 1); 4, the node code is typed into `rikuri.local`, with a 6-digit check compared on both screens and the password confirmed (D31); 5, the mDNS experiment comes first (task 4, D30). Questions 6 and 7 stay open and are asked before the task that needs them (6 before task 6, 7 before task 4).

**Question 3 answered 2026-12-11** (owner, relayed by the Hermes conductor): "option 1, no new dependency: build the join from ring (fresh key exchange inside TLS, commit-before-reveal, the 6-digit check derived from the exchange, the 8-digit code checked by an HMAC keyed by the code over the whole exchange, 5-wrong-tries limit on the new node); written up with its tests and mutation-checked." The owner added that the node keys, the CA and the join exchange are revisited when Bitcoin's post-quantum plan lands (January 2027, Bitcoin Optech #434): a review trigger in the threat model's T27. **Where "Add a node" lives in task 3:** not answered by the owner; the conductor took the recommendation (option A): on each signed-in node's own page, moved to `rikuri.local` by task 4; the owner may change this.

**Task 3's two questions answered 2026-12-11** (owner, relayed by the Hermes conductor: "1a and 2A"): (1a) the new node asks on its own screen (console), "type JOIN to join your household", then shows the 8-digit code; the first web page stays today's claim flow for a new household (this replaces P4 step 1's choice on the first web page). (2A) today's start order stays: every node makes its own CA at its first start, and "Join" replaces it with the household CA and re-issues the certificate, with its own tests (this replaces P4 step 1's "no CA until the choice is made").

1. **Accept the design** (A in §6), or choose B or C, with the costs above.
2. **Name constraints as a condition:** the household CA is constrained to `.local` and private addresses, and a device class that ignores them is reported to you before release (recommended), or no constraints (any stolen node's key could intercept every site on every device).
3. **The node join's PAKE** is a new third-party dependency (a reviewed crate for CPace or SPAKE2). Approve it (recommended: the standard tool for a short code), or have it built from the libraries already in the tree (argon2 and HMAC over the TLS connection; no new dependency, but a protocol of our own to audit).
4. **Which way the node code goes:** shown on the new node's screen and typed at `rikuri.local` (recommended: never typed over plain HTTP), or shown at `rikuri.local` and typed on the new node's page, as the old node did.
5. **The mDNS mechanism for `rikuri.local`:** an experiment trying the control plane's own one-name responder first, Avahi second (recommended); or Avahi straight away (a new OS package and a second responder).
6. **After a stolen node:** the household re-key recommended but optional (recommended), or always forced (every device installs again, even after a plain disk failure).
7. **One-time tickets** from `rikuri.local` to each node's pages so the owner signs in once (recommended), or sign in on each node's page.
