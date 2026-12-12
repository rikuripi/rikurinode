# Build Record — household task 4, part 1: the mDNS experiment (D29 P8, D30)

| | |
|---|---|
| **Date** | 2026-12-12 |
| **Author / session** | Claude (Hermes conductor, unattended build session) |
| **Branch** | `exp/household-t4-mdns` (worktree `~/wt/rikurinode-household-t4`); draft PR #222 |
| **Commits** | see the evidence log |
| **Status** | Experiment run off the image; result: **option B looks feasible, with two changes** (below), **not chosen**: the plan asks for the experiment on the image, which has not run (verifier round 1, I1). Waiting for the owner: the image run, or this run accepted in its place, then keep/simplify/drop, before any election or responder code (owner, 2026-12-12, answer 2b) |
| **Change type** | ops (experiment; documents and evidence only, no product code) |

## Task Contract

1. **Outcome:** the owner gets a measured answer to "can the node answer for `rikuri.local` itself, beside the system's own mDNS (systemd-resolved)?", with keep, simplify or drop for plan P8's option B, and the facts about Avahi (option A) that decide whether it is the fallback.
2. **Scope:** household HTTPS plan §8 item 4, its first part only (owner's answer 2b, 2026-12-12: "start task 4 with the mDNS experiment ... its keep/simplify/drop result comes back to the owner before the election code"). Risk tier: **high-risk** (the conductor's classification for task 4: it decides a new network-facing component; the owner merges). Files: this record, its evidence folder (a disposable prototype responder and harness, with their recorded output), `docs/architecture/household-https-plan.md` (P8's result, §8 rows 3b and 4, §10 question 7's answer), D30's row in `docs/architecture/platform-plan.md`. **Not included:** the election, the heartbeats, any responder in the control plane, the sign-in tickets of question 7, any image change, any new package. The prototype never becomes product code (AGENTS.md §6, experiments).
3. **Done when:** (a) recorded runs show, against the real systemd-resolved 259 with the image's own `resolved.conf.d` files, whether a second socket on UDP 5353 receives and answers queries for `rikuri.local` while resolved keeps answering for the host name, in both start orders; (b) the same runs show what happens to unicast queries to port 5353, to the node's own lookups, to a conflict found while probing and one found later (withdraw, never rename), and to a goodbye; (c) Avahi's behaviour on a name conflict is read from its source and cited; (d) the result and what it does **not** prove are written in P8 and §8; (e) link checks, `git diff --check`, and the full gate pass locally, and CI's `Full gate (Ubuntu)` on the PR head.
4. **Authority:** files above; unprivileged Linux namespaces on this server (no host network, no host `/run`, no system bus); the host's own `systemd-resolved` binary run inside them; reading systemd's and Avahi's source on GitHub. Git on this branch, push, a draft PR. No Docker for the experiment, no new dependency, no package installed. The independent verifier runs afterwards, by the conductor.
5. **Limits:** one task; at most two repair cycles and two review rounds; 90 minutes for this session.

## 0. Intent

- [x] Problem: P8 needs one node to answer for a second name, `rikuri.local`, but systemd-resolved publishes only the host name (systemd issue #34852). P8 offered two ways: B, the control plane's own one-name responder, if it can share UDP 5353 with resolved; A, Avahi, a new package and a second full responder whose conflict behaviour was unchecked.
- [x] Owner decisions (2026-12-12, relayed by the Hermes conductor, "1a and 2b"):
  - (1a) §10 question 7: "one-time sign-in tickets from rikuri.local to each node's page: signed by the host's node key, single use, 60 seconds, naming one node, with replay tests." Recorded in the plan's §10 and D30's row; built with task 4's later parts, not here.
  - (2b) "start task 4 with the mDNS experiment (whether the node can answer for rikuri.local itself alongside the system's mDNS); its keep/simplify/drop result comes back to the owner before the election code."
- [x] Owner approved the intent: directive 5 (2026-12-11) and the answer above. Started after #221 merged (2026-12-12T21:32:23Z, `ab30c38`).

## 1. The experiment

**Question:** can a second mDNS responder, bound to UDP 5353 beside systemd-resolved with `MulticastDNS=yes`, answer LAN queries for `rikuri.local` without taking anything away from resolved, and can it keep P8's rule "probe, withdraw on conflict, never rename"?

**Environment (disposable):** `outer.sh` starts `run.sh` in new user (mapped through `/etc/subuid`, so resolved drops to its own user as on the image), network, mount, UTS and PID namespaces. Two network namespaces joined by a veth pair stand for the node (`192.168.77.1`, host name `rikuri-exp`) and a phone on the LAN (`192.168.77.2`). `/run` is a fresh tmpfs holding the image's own `90-rikuri-mdns.conf` and `90-rikuri-no-llmnr.conf`; there is no system bus. resolved is this server's real binary, systemd 259 (259.9-0ubuntu0.1), the same major version as the image's (systemd 259, record `2026-11-10-plat01-mdns-allow-list.md`), on kernel 7.0.0. Nothing survives a run.

**Prototype (`proto_mdns.py`, stdlib Python, not product code):** binds UDP 5353 with `SO_REUSEADDR`, joins 224.0.0.251, probes `rikuri.local` three times 250 ms apart (RFC 6762 §8.1), exits with 3 (withdraws) on any answer from another address while probing or later, announces twice, answers A queries (multicast for mDNS queries; unicast with the question echoed and TTL 10 for legacy queries from another port, §6.7), and sends a goodbye (TTL 0) on SIGTERM. `PROTO_BIND=group` binds the group address `224.0.0.251:5353` instead of `0.0.0.0:5353`.

**Cases** (each in both bind modes, files `01`–`08`): resolved first, prototype second; prototype first, resolved second; a foreign responder on the phone already holding `rikuri.local`; a foreign responder announcing it after the prototype holds it.

## 2. Results

| What | Bind `0.0.0.0` | Bind group address | Evidence |
|---|---|---|---|
| Both sockets bind 5353 (resolved first) | Yes; no warning | Yes; no warning | `01`, `05`: `ss` lists resolved's 5353 sockets, the prototype logs its bind |
| Both bind (prototype first) | Yes; resolved logs `mDNS-IPv4: There appears to be another mDNS responder running ...` and binds with `SO_REUSEADDR` | Same | `02`, `06` |
| Phone: `rikuri-exp.local` (resolved) and `rikuri.local` (prototype), legacy and mDNS queries | All four answered, either order | All four answered, either order | `01`, `02`, `05`, `06` |
| Unicast query to `192.168.77.1:5353` | Goes to **one** socket, the one bound last: resolved-first, the prototype gets it and resolved's host name goes **unanswered** | resolved always gets it; `rikuri.local` sent that way is unanswered | `01` (hostname `exit 1`), `02`, `05` (hostname answered, `rikuri.local` `exit 1`) |
| The node's own lookup of `rikuri.local` through resolved | `MaxAttemptsReached` | Same | `01`, `05`; the prototype logs that it answered resolved's queries; resolved drops mDNS packets from its own addresses (source below) |
| Conflict while probing | Withdrew (exit 3); the phone sees one `rikuri.local`; `rikuri-2.local` does not exist | Same | `03`, `07` |
| Conflict after holding the name | Withdrew (exit 3) | Same | `04`, `08` |
| Goodbye on stop | The phone sees `rikuri.local A 192.168.77.1 ttl 0`; resolved keeps answering its name | Same | `01`, `05` |

**Sources read (2026-12-12):**

- systemd v259 `src/resolve/resolved-mdns.c`, `manager_mdns_ipv4_fd()` and `_ipv6_fd()`: resolved first binds without `SO_REUSEADDR` "to detect another mDNS responder", warns and retries with it if the port is taken, and otherwise sets `SO_REUSEADDR` after binding "for the case that the user really wants multiple mDNS responders"; `on_mdns_packet()`: "Refuse traffic from the local host, to avoid query loops" for packets from port 5353 (<https://github.com/systemd/systemd/blob/v259/src/resolve/resolved-mdns.c>). `resolved-link.c`: a link's mDNS support defaults to yes, so no bus or network manager was needed in the experiment.
- Avahi v0.8 `avahi-utils/avahi-publish.c`, `entry_group_callback()`: on `AVAHI_ENTRY_GROUP_COLLISION` an address publication takes `avahi_alternative_host_name()` and prints "Name collision, picking new name"; `avahi-daemon/main.c`: on `AVAHI_SERVER_COLLISION` the daemon renames its own host name ("Host name conflict, retrying with ...") (<https://github.com/avahi/avahi/blob/v0.8/avahi-utils/avahi-publish.c>, <https://github.com/avahi/avahi/blob/v0.8/avahi-daemon/main.c>). Read, not run: Avahi is not installed here and none was installed.

## 3. Result off the image: option B looks feasible, with two changes (not a choice)

The plan (P8) recommends "an experiment on the image" before B is chosen. This run used this server's systemd-resolved 259.9 (Ubuntu's build) on kernel 7.0, not the image (Fedora's 259.10, NetworkManager, `rikuri-mdns-links`). So what follows is a recommendation for the owner, not a selection of B. The image run cannot be made on this server: it has no `/dev/kvm` and no QEMU, and Docker is used here only through the repository's own scripts.

- **Feasible:** a second responder shares UDP 5353 with resolved on systemd 259, answers `rikuri.local` to a LAN device in both start orders, and can follow "probe, withdraw, never rename, goodbye" because that logic is ours. No OS package is added.
- **Change 1, bind the group address** (`224.0.0.251:5353`, and `ff02::fb` for IPv6), not `0.0.0.0`: with `0.0.0.0` the kernel hands a unicast datagram to one socket only, and a responder started after resolved silently takes resolved's unicast queries for the host name (case `01`). Bound to the group, the cost moves to `rikuri.local` alone: a device that asks it unicast (RFC 6762 §5.5) gets no answer from the prototype and falls back to asking the group.
- **Change 2, start after resolved** (systemd ordering): resolved then binds cleanly; otherwise it logs a warning on every start or restart.
- **What this means for the host node:** its own resolved cannot resolve `rikuri.local` while it serves it. The host must never need to look itself up by that name; other nodes and devices can.
- **Avahi as the fallback is worse than P8 assumed:** both the daemon and `avahi-publish -a` rename on a conflict, against P8's rule; using it would need our own D-Bus client that drops the entry group on `COLLISION`, on top of the new package and a second full responder that would also take over the host name from resolved.

**Not proven by this experiment** (each is part of task 4's later parts, or the owner's to choose):

- the image itself: Fedora's systemd 259 build and NetworkManager, a real Ethernet or Wi-Fi LAN, and `rikuri-mdns-links`' per-link allow-list (PLAT-01), which a responder of our own must also obey;
- IPv6 (`AAAA`, `ff02::fb`) and the negative answer (NSEC, RFC 6762 §6.1) a device expects for a type the name does not have;
- real devices (iPhone, Android, macOS, Windows, Linux) resolving `rikuri.local`; RFC 6762 §8.2's simultaneous-probe tie-break between two of our nodes (the prototype withdraws on any answer, which covers the probe-against-a-holder case only);
- a hostile or malformed packet: the prototype has a size cap and a bounded name decoder but no fuzzing. Product code needs the fuzzed, size-capped parser P8 already lists.

## Evidence log

Folder: [`evidence/2026-12-12-household-t4-mdns-experiment/`](evidence/2026-12-12-household-t4-mdns-experiment/).

- `PROTO_BIND=<any|group> sh outer.sh <case>`, one run per file, output with the exit status: `01-resolved-first-bind-any.out`, `02-proto-first-bind-any.out`, `03-conflict-bind-any.out`, `04-late-conflict-bind-any.out`, `05-resolved-first-bind-group.out`, `06-proto-first-bind-group.out`, `07-conflict-bind-group.out`, `08-late-conflict-bind-group.out`. Every run ended `+ exit 0`; the per-query `exit` lines inside are the prototype's own results (0 = an answer arrived, 1 = none in 2 s).
- Runs: a first set at 21:43–21:47 UTC found the results below; the harness was then changed twice, for lint only (shellcheck: `$P` split into `python3 "$PY"`, `kill "$RES"`; `git diff --check`: trailing blanks stripped from `ss`'s output), and all eight files were made again at 21:51–21:53 UTC with the committed scripts (same results). `shellcheck --severity=style` is clean on both scripts.
- Key lines, case `01` (resolved first, bind `0.0.0.0`), copied from the file (line numbers in it):

```text
9:UNCONN 0      0            0.0.0.0:5353      0.0.0.0:*    users:(("systemd-resolve",pid=22,fd=9))
12:21:51:43 bound 0.0.0.0:5353 with SO_REUSEADDR (PROTO_BIND=any), joined 224.0.0.251 on 192.168.77.1
19:21:51:45 ANSWER from 192.168.77.1: rikuri-exp.local A 192.168.77.1 ttl 120
23:21:51:47 ANSWER from 192.168.77.1: rikuri.local A 192.168.77.1 ttl 10
36:Method call io.systemd.Resolve.ResolveHostname() failed: io.systemd.Resolve.MaxAttemptsReached
40:21:52:01 ANSWER from 192.168.77.1: rikuri.local A 192.168.77.1 ttl 10
44:21:52:05 answers: 0
48:21:52:05 SEEN from 192.168.77.1: rikuri.local A 192.168.77.1 ttl 0
```

  (Lines 40 and 44 are the two queries sent unicast to the node: `rikuri.local` answered by the prototype, `rikuri-exp.local` unanswered by resolved.)

- Case `05` (resolved first, bind group): unicast for `rikuri.local` `exit 1`, for `rikuri-exp.local` `ANSWER ... ttl 120`.
- Cases `03`/`07`: `CONFLICT: 192.168.77.2 answered for rikuri.local while probing; withdrawing, not renaming`, `prototype exit 3`, and the phone's query for `rikuri-2.local` `exit 1`.
- Cases `02`/`06`: resolved's log `mDNS-IPv4: There appears to be another mDNS responder running, or previously systemd-resolved crashed with some outstanding transfers.`
- Checks for this documentation change: see "Checks" below.

## Checks

- **Local full gate, Pass:** `RIKURI_UI_LOCAL=1 scripts/quality/full-gate.sh` at `be77a21` (the experiment commit), exit 0, ending `full-gate: all 11 steps passed` (step 11 warned, as it does without a token: "advisory audit: no token ... so the last run was not checked"). All eleven steps ran on this server, including the UI build and render tests in Docker (`727 passed`) and the Rust steps with the smoke run; nothing in this change is checked by the Rust or UI steps.
- After that run only this "Checks" section and the Status line changed (this record, documentation only); `git diff --check`, `repo_hygiene.py` and `debt_ratchet.py --base origin/main` are rerun on the final commit (below), and CI's `Full gate (Ubuntu)` on the PR head is the reference run.
- **Links:** the new links (`../build-records/2026-12-12-household-t4-mdns-experiment.md` from the plan, `evidence/2026-12-12-household-t4-mdns-experiment/` from this record) resolve to files in this commit; the cited GitHub sources were read at the tags named (systemd `v259`, Avahi `v0.8`).
- **Independent check:** not run by the builder; the conductor runs the verifier on the PR head.

## Verifier round 1 and repair 1

- **Round 1: FAIL** at `1d664bc` (openai-codex/gpt-5.6-sol; report `~/reviews/rikurinode/pr222-1d664bcce-r1.md`, outside git). One Important finding, no nits.
- **I1, approved-plan divergence:** P8 recommends "an experiment on the image" before choosing B, but the change recorded "keep option B" from a run on the agent server (Ubuntu's systemd 259.9), not on the image (Fedora's 259.10, NetworkManager, `rikuri-mdns-links`). **Disposition: fixed in documents (repair 1 of 2).** The plan's P8 result, its §8 row 4 and this record's Status line and section 3 now say that B looks feasible off the image and is **not chosen**: the choice waits for the image run or for the owner accepting this run in its place, then keep/simplify/drop. The image run was not attempted here: this server has no `/dev/kvm` and no QEMU, and Docker is used only through the repository's scripts; running it in CI would need a new workflow, a control change that is the owner's. That choice goes to the owner with the PR.
- No deterministic check is added for this finding: it is a wording claim in a plan, which no repository check can judge; the rule it breaks (no claim beyond the evidence) is already the owner's standing rule (b).
- After the repair, on the working tree before the repair commit: `git diff --check` exit 0, no output; a relative-link check of the three changed documents `local_links=20 problems=0`; `repo_hygiene.py .` exit 0; `debt_ratchet.py --base origin/main .` `ok, 10 counters at their floors`. The full gate was not rerun locally: the repair changes only these documents, which its Rust and UI steps do not check; CI's `Full gate (Ubuntu)` on the new head is the reference run.

## Verifier round 2

- **Round 2: PASS** at `2824ceb` (openai-codex/gpt-5.6-sol; report `~/reviews/rikurinode/pr222-2824cebc0-r2.md`, outside git). I1 is closed; no Important finding open, no nits. Review rounds used: 2 of 2; repairs used: 1 of 2.
- `Full gate (Ubuntu)` was green on `2824ceb`; after this documentation-only closeout commit it is rechecked on the final head. This commit changes only this section; the reviewed content is unchanged.
- Merge: high-risk, so the owner merges. Still open for the owner: run the experiment on the image, or accept this off-image run in its place, then keep, simplify or drop option B. No election, heartbeat or responder code starts until then.
