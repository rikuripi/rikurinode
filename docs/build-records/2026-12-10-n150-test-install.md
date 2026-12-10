# Build Record — the N150 test install of 2026-12-10, and the runbook's Chrome step (stage 1, install runbook step 10)

| | |
|---|---|
| **Date** | 2026-12-10 |
| **Author / session** | Claude (Opus 5.5), unattended Hermes conductor session (build phase) on the owner's agent server `srv2208811` |
| **Branch** | `docs/n150-install-1210`, from `main` at `b9a16c4`; worktree `/home/hermes/wt/rikurinode-n150-install-1210` |
| **Commits** | `0f3e3e9` (record and runbook line), `97ebff8` (local gate evidence), this line; PR #215 |
| **Status** | DONE: verifier PASS round 1 at `e9e74c0`, `Full gate (Ubuntu)` green there; merged by the agent under AGENTS.md §6 once green on this closeout commit |
| **Change type** | observation (the owner ran the runbook) and runbook text; no code |

## Intent: the owner's words

- Owner, 2026-12-10, standing directive 2 to the conductor: "N150 test install from publish run 48625761564 (rikuri-node-45.20261210.10.iso): install, Secure Boot/TPM checks, recovery passphrase typed back, claim code, claim and naming (N150IoT) all worked. Observations: (1) Chrome on macOS refused the node until the owner fully quit and reopened Chrome after installing the CA; Safari worked at once. (2) http://rikurisetup.local did not open from the Mac or iPhone on Wi-Fi (node on Ethernet, same router 192.168.68.x); the IP worked; after naming, N150IoT.local resolved fine (dns-sd -G v4 gave 192.168.68.65). Routine docs task: record this result in a Build Record and add to install-node.md step 10 that Chrome must be quit (Cmd+Q) and reopened after the certificate is installed; add the rikurisetup.local miss as a backlog item to investigate (not reproduced; the node has been renamed). Merge yourself under AGENTS.md §6 if routine."
- Taken after B0.4 (PR #214, waiting for the owner's merge), as standing directive 4 (owner, 2026-12-10) allows. This task does not depend on #214.

## Task Contract

1. **Outcome:** the owner's 2026-12-10 install is on record, and a novice using Chrome on a Mac is told to quit and reopen Chrome after installing the certificate, instead of meeting a refusal with no explanation.
2. **Scope:** routine (documentation only; BUILD-PROCEDURE "Risk tiers"). This record; one sub-bullet in `docs/runbooks/install-node.md` step 10; the rikurisetup.local miss as a backlog item below. **Not included:** any change to the setup pages (`ui/`), mDNS or the control plane; investigating the `.local` miss; any action on the N150.
3. **Done when:** the record states the owner's observations word for word with the run they came from; step 10 carries the Chrome line; the backlog item is listed; link and citation checks and `git diff --check` pass; `Full gate (Ubuntu)` is green on the PR's head.
4. **Authority:** these two files; commit, push, the task's PR; merge by the agent under AGENTS.md §6 when every condition holds. Read-only `gh` calls to cite the publish run. No verifier pass: documentation only, routine (AGENTS.md §5). Nothing runs against any node.
5. **Limits:** one task; at most two repair cycles and two review rounds. The conductor's session budget is 90 minutes.

## What the owner observed (owner, 2026-12-10)

- **Media:** publish run `48625761564` (`Publish the OS image`, on `main` at `b9a16c4`, conclusion success, <https://github.com/rikuripi/rikurinode/actions/runs/48625761564>; its job "Build the USB installer from the signed digest, with no credential" passed), install file `rikuri-node-45.20261210.10.iso`.
- **Worked as the runbook says:** the install, the Secure Boot and TPM checks, typing the recovery passphrase back, the claim code, the claim, and naming the node `N150IoT`.
- **Observation 1, Chrome on macOS:** Chrome refused the node until the owner fully quit and reopened Chrome after installing the CA; Safari worked at once. The runbook said nothing about this; step 10 now does.
- **Observation 2, `rikurisetup.local`:** `http://rikurisetup.local` did not open from the Mac or the iPhone on Wi-Fi (the node on Ethernet, on the same router, `192.168.68.x`). The node's IP address worked. After naming, `N150IoT.local` resolved (`dns-sd -G v4` gave `192.168.68.65`). Not reproduced; the node no longer answers to `rikurisetup.local`, having been renamed.

## Backlog (not started; not this task)

- **B-1, `rikurisetup.local` missed on 2026-12-10.** From a Mac and an iPhone on Wi-Fi, the node on Ethernet behind the same router, the setup name did not resolve, while the node's own name did after the rename. On 2026-11-26 the same Mac resolved `rikurisetup.local` (`docs/build-records/2026-11-26-n150-cert-steps.md`, step 10). To investigate on the next fresh install: whether the setup name is announced at all at first start (the claim screen's moment versus the name's), and what `dns-sd -G v4 rikurisetup.local` returns from the Mac. Runbook step 9 already says the address always works.
- **B-2, the setup page's Mac steps say nothing about Chrome.** `ui/src/i18n/en.json` `steps.mac.*` lists Keychain Access and Always Trust only; a novice who uses the page, not the runbook, meets the same refusal. Adding the quit-and-reopen line there is a UI change, outside this task.

## Evidence log

```text
$ gh run view 48625761564 --json headSha,headBranch,conclusion,createdAt,displayTitle,workflowName,url
{"conclusion":"success","createdAt":"2026-12-10T19:14:31Z","displayTitle":"Publish the OS image","headBranch":"main","headSha":"b9a16c475023c29779e4df9ecbd947017a03bb63","url":"https://github.com/rikuripi/rikurinode/actions/runs/48625761564","workflowName":"Publish the OS image"}
$ gh run view 48625761564 | grep -i -E "iso|sha|artifact|install"
✓ Build the USB installer from the signed digest, with no credential in 5m53s (ID 149447109889)
ARTIFACTS
install-media
```

Documentation checks (AGENTS.md §5), on the two changed files: every relative link and every cited `docs/`, `ui/`, `scripts/` path resolves (a scratch script reading both files; its one miss is this record's own branch name, `docs/n150-install-1210`, which is not a path), and `git diff --cached --check` is clean:

```text
docs/build-records/2026-12-10-n150-test-install.md path docs/runbooks/install-node.md True
docs/build-records/2026-12-10-n150-test-install.md path docs/build-records/2026-11-26-n150-cert-steps.md True
docs/build-records/2026-12-10-n150-test-install.md path ui/src/i18n/en.json True
docs/runbooks/install-node.md path docs/build-records/2026-10-29-install-media.md True
docs/runbooks/install-node.md path docs/build-records/2026-11-06-5c1-control-plane-on-node.md True
docs/runbooks/install-node.md path docs/build-records/2026-11-10-5c2-names-and-mdns.md True
docs/runbooks/install-node.md path docs/build-records/2026-11-11-5c3a-ui-pipeline.md True
docs/runbooks/install-node.md path docs/runbooks/publish-os-image.md True
DIFFCHECK_OK
```

Local full gate at `0f3e3e9` (the change as committed; the record's later edits are text in this file only), on this server with `RIKURI_UI_LOCAL=1`: exit code 0, all 11 steps run here.

```text
$ RIKURI_UI_LOCAL=1 scripts/quality/full-gate.sh; echo rc=$?
== 11/11 the weekly advisory audit's last run on main (TEST-05: warns when older than eight days, failed or unreadable; never fails the gate)
full-gate: warning: advisory audit: no token (GITHUB_TOKEN or GH_TOKEN), so the last run was not checked
full-gate: all 11 steps passed
rc=0
```

## Verification and closeout

- **`Full gate (Ubuntu)` at `e9e74c0`:** pass (5m40s), <https://github.com/rikuripi/rikurinode/actions/runs/48669307937/job/149590825017>. The image jobs were skipped (no image change).
- **Verifier, round 1:** PASS at `e9e74c0` (base `b9a16c4`), reviewer `openai-codex/gpt-5.6-sol`, run by the conductor in a separate process; report `~/reviews/rikurinode/pr215-e9e74c0f5-r1.md` (outside git). Important findings: none. The Task Contract did not require this pass (documentation only, routine); the conductor ran it anyway, and it is recorded as extra evidence. Rounds used: 1 review, 0 repairs.
- **Nit 1 (the record has no Plan section from the template):** accepted, not changed. The Task Contract's "Done when" carries the acceptance criteria, and the verifier used it as such; a Plan section added after review would change nothing it checked.
- **Nit 2 (stale Status line):** fixed in this closeout commit (the Status line above).
- **Closeout commit:** this section and the Status line only; no runbook or other file changes after review. `Full gate (Ubuntu)` is observed again on this commit before merge.
