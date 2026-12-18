# Build Record — the owner runs the N150's update drill cases from the node's own screen

| | |
|---|---|
| **Date** | 2026-12-18 |
| **Author / session** | builder (Claude, Hermes conductor, unattended) |
| **Branch** | `drill/n150-update-menu` (worktree `/home/hermes/wt/rikurinode-update-drill-menu`) |
| **Commits** | `cd238b8`, `762152c` (part 1); `63518d4`, `147734a`, `ca3d4b3`, `9265aa2` (part 2); `051e3dc` (part 3); `e65a864`, `5bc296a` (part 4); `7ed2678`, `1573fd0` and this record (mutant repairs, evidence); `c7f2398` (red), `0df4bcb` (repair 1, verifier r1 I1); `4fee68c` (red), repair 2's fix and record |
| **Status** | PR #229 open, ready for the owner's merge (high-risk): parts 1 to 4 built; verifier round 1 FAIL (I1), repairs 1 and 2; verifier round 2 PASS at `fbcf224`; VM drill and `Full gate (Ubuntu)` green there; nit 1 (one Rust mutant) open as "Please confirm" item 7 |
| **Change type** | feature (drill tooling) + runbook |

Supersedes the draft contract of 2026-12-11 (branch
`drill/n150-update-trigger-contract`, commit `006337f`, never pushed), which
asked the owner to choose A, B or C. The owner chose A.

## Task Contract

1. **Outcome:** the owner, at the N150 with its own screen and keyboard and no
   command line, runs the four update cases of the stage 1 drill (platform
   plan §4.1, stage 1 row): a power cut while an update is applied, a power cut
   while the new image first boots, an update that fails to apply, and a
   deliberately broken update that must roll back by itself; each ends with the
   boot cause the node recorded and `bootc status`'s names shown on screen.
2. **Scope:** owner directive 4 (2026-12-11), option A. **High-risk** (updates
   and rollback, root code, a new console action). Parts, built in this order
   on one branch, one PR once the whole path works:
   1. the drill program `image/rootfs/usr/libexec/rikuri/update-drill`
      (Python, as `boot-cause` is): the fixed case list, the release name's
      check, the menu's words, the hold and cue steps; unit tests in
      `image/tests/test_update_drill.py`;
   2. its wiring: `rikuri-update-drill.service` (root, on tty1, conflicting
      with the claim screen and starting it again on exit), a polkit rule that
      lets the control plane's user start exactly that unit, `DRILL` on the
      claim screen (`console.rs`) starting it, the image checker's rules;
   3. the CI VM drill driving one case through the menu over the serial
      console, and the runbook `docs/runbooks/n150-update-drill.md`;
   4. `publish.yml`'s input publishing one signed, deliberately broken image
      under a `drill-broken-…` name (the owner approved this control change in
      directive 4).

   **Not included:** the control plane's update feature, ADR 0007's general
   root helper, any web page or API route, any network-reachable trigger, UPS
   cases (stage 4), the Pi. **Dropped from directive 4:** the runbook's
   "two-node case (power off the rikuri.local host)": the owner's scope
   direction of 2026-12-17 cuts multi-node from Stage 1 (directive 2, PR #226),
   so there is no second node or rikuri.local host to drill.
3. **Done when:** the CI VM drill runs at least one case through the menu
   (typed over the serial console) and sees the right boot cause; tests prove
   the menu does nothing on any input but its exact words, the program refuses
   any image outside `ghcr.io/rikuripi/rikurinode:<tag>` and any action off its
   list, and acts only on words read from the physical console by the root
   process itself; the image checker still finds no shell login; the local full
   gate and CI's `Full gate (Ubuntu)` pass; the verifier passes; the owner
   merges. Running the drill on the N150 is the owner's own later step and
   closes nothing by itself (directive 5).
4. **Authority:** files under `image/`, `control-plane/` (the console),
   `.github/workflows/publish.yml` (part 4, owner-approved control change),
   `docs/runbooks/`, this record, README status lines; task branch, commits,
   push, a draft PR. Independent verifier pass required (run by the
   conductor). No deploy, no publish run, no live node.
5. **Limits:** one task, at most two repair cycles and two review rounds;
   each conductor session's 90-minute budget, the time used reported at each
   handoff.

## 0. Intent

- [x] Problem (owner): the stage 1 drill's update cases must be run on the
      N150, which has no shell login (sshd off, no getty on tty1).
- [x] Outcome: as in the contract.
- [x] Owner approved the intent: directive 4 (2026-12-11), "the update drill,
      option A as drafted".
- [ ] Open questions: none blocking; the mechanism choices under "Please
      confirm" below go into the PR body.

## 0b. Spec

- **Requirements (from directive 4 and the standing rule of 2026-12-11):**
  - the menu opens only by typing `DRILL`; each step needs a typed word, never
    Enter alone; any other input does nothing;
  - a fixed list of actions: `bootc switch` to
    `ghcr.io/rikuripi/rikurinode:<tag>` (the node's signature policy refuses an
    unsigned image, CI drill case 4), reboot, and the three holds the CI drill
    uses (`image/drill/vm_drill.py`: `FINALIZE_HOLDS`, `FINALIZE_FAILS`, the
    first-boot hold);
  - the screen cues when to pull the power and, after each boot, shows the
    recorded cause (`/run/rikuri-boot-cause/this-boot.json`) and `bootc
    status`'s booted, staged and rollback images;
  - every failure is shown on the screen and logged to the journal, never
    swallowed (standing rule c).
- **Design: the root program reads the keyboard itself.** The claim screen
  runs as `rikuri-control`, the same user as the network-facing control plane.
  If the screen wrote a request that a root unit acted on, anyone who took over
  the control plane could make the node switch to any signed tag (an old,
  vulnerable release, or the broken drill image) and reboot. So the claim
  screen only *starts* `rikuri-update-drill.service` (polkit allows that one
  verb on that one unit to that one user); the root service takes tty1 and
  reads every word of the menu, the release name and the confirmation from the
  physical keyboard itself. A compromised control plane can at most show the
  drill menu on the monitor; nothing happens unless someone types at the node.
  - Rejected: a request file written by the screen and acted on by a root path
    unit (above); a separate tty for the drill (the monitor shows tty1 only,
    owner directive 11, 2026-12-11).
- **Holds, corrected from the draft:** the draft said every hold lives in
  `/run`. The first-boot hold must survive the reboot into the new image, so,
  as in the CI drill, its flag is in `/var/lib/rikuri-drill/` and its drop-in
  in `/etc/systemd/system/greenboot-healthcheck.service.d/` (ostree carries
  `/etc` into the new deployment). It releases itself: the hold step records
  the boot it held; at any later boot it removes its flag and drop-in and lets
  the boot continue, and it gives up after a fixed wait (shown on screen) if
  the power is never cut. The finalize holds stay in `/run`.

## Please confirm (goes into the PR body)

1. The root drill service reading the keyboard itself, started through one
   polkit rule (why: above; undo: remove the rule and the unit).
2. The first-boot hold's flag in `/var` and drop-in in `/etc`, removed by the
   program itself at the next boot (why: it must outlive the reboot; undo:
   drop case 2).
3. Anyone at the node's keyboard can run the drill, as option A stated, and
   so can switch the node to any signed release, an older one included. The
   claim screen does not advertise `DRILL`; only the runbook names it. (Undo
   or tighten: ask for the owner's password in the menu, a separate task.)
4. The CI drill presses keys through a QMP monitor socket QEMU opens in the
   runner's work folder (owned by the runner's user, as the console socket
   is), so the typed words reach tty1 as the N150's keyboard does (why: the
   serial port would test a path the owner never uses; undo: drop
   `Drill.update_drill` and the `-qmp` argument).
5. The drill-broken image is the drilled release image plus the CI drill's
   own always-failing required check, published only by a run the owner
   starts with kind `drill-broken`, under `drill-broken-<fixed tag>`, signed
   with the project's key, and never made into an install stick. A node only
   reaches it if someone types its name in the drill's `BROKEN` case (which
   takes no other name) or runs `bootc switch` by hand; the future update
   feature must refuse `drill-broken-` names (noted for that task). (Undo:
   remove the input, the step and the `iso` condition.)
6. `CUT-BOOT`'s cue may be drawn over by the claim screen on tty1 (not seen
   yet; the N150 run will show it); the runbook tells the owner to cut within
   ten minutes of the restart either way, inside the hold's 600 s. If the
   owner's run shows it covered, a follow-up can stop the claim screen while
   the hold runs.
7. (From verifier round 1, nit 1.) CI's `Rust mutants (changed lines)` is
   red on one survivor: `start_drill` in `main.rs` replaced with `Ok(())`.
   It is the claim screen's one-line call to systemd over the real system
   bus, which no `cargo test` may reach (the same reason as the four entries
   already in `control-plane/.cargo/mutants.toml`); the VM drill's "the
   update drill's menu opens when DRILL is typed at tty1" kills it (under
   the mutant, DRILL starts nothing and the menu never opens). The fix the
   repository's rules allow is a fifth `exclude_re` entry naming that check,
   but that list is pinned by `test_workflows.py` and is a control change,
   so it is not made here. Options: (a) approve the entry as a follow-up
   (the check goes green); (b) leave the check red on this PR and merge on
   the VM drill's evidence; (c) ask for a different design.

## Evidence log

### Part 1: the drill program's logic

- **Red** (commit `cd238b8`): `image/tests/test_update_drill.py` on a stub
  that refuses everything: `Ran 30 tests`, `FAILED (failures=24, errors=1)`;
  the rest of `image/tests` passed
  (`evidence/2026-12-18-n150-update-drill-menu/01-red.out`).
- **Test changes after the red commit, with their reasons:**
  - `test_runs_in_order_and_writes_files` and
    `test_a_write_that_fails_stops_before_the_reboot` now pass their temporary
    path as `writes=`: the red versions expected `execute()` to write any path,
    which contradicts the same suite's rule that it writes only the three drill
    files (`test_an_action_off_the_list_is_refused`). Neither assertion was
    loosened.
  - Added, from hand mutants that survived the first batch:
    repositories that merely start with the project's name
    (`ghcr.io/rikuripi/rikurinodeX:t1`, `…rikurinode-x:t1`, `…rikurinode@t1`)
    are refused by `plan()` and `execute()`; `exit` and `Exit` do nothing (the
    words are exact); after DONE or LEFT every input returns an empty step.
    The redundant `startswith(REPO + ":")` checks were removed, since
    `image_ref(tag) == ref` already implies them, which the new test pins.
  - The hold test's cue reads the flag only while it exists (a
    `ResourceWarning` and a crash on the second cue in my rewrite).
- **Green:** `python3 -m unittest discover -s image/tests -p
  'test_update_drill.py' -v`: `Ran 31 tests`, `OK` (`02-green.out`); the whole
  of `image/tests`: OK; `repo_hygiene.py`: exit 0.
- **Hand mutants** (`drill-mutants.sh`, the verifier skill's `mutate.sh`, one
  mutant per line): 31 of 31 caught (`03-mutants.out`), covering the tag
  grammar, the repository check, each case's action order, the menu's exact
  words, the runner's list and failure paths, the hold's three endings and its
  exit 0, and the report. **A harness pitfall found and fixed:** Python caches
  the bytecode of a module loaded by `SourceFileLoader` in `__pycache__`,
  keyed by the source's mtime and size, so a same-size mutant restored within
  the same second ran stale code (a run after the batch still executed the
  `digest[:12]` mutant). Separately, the first batch's baseline failed on a
  bug in my rewritten test, so every mutant in it counted as caught and that
  batch is discarded. The batch now runs with
  `PYTHONDONTWRITEBYTECODE=1` after deleting the cached file, and the baseline
  is checked green first.
- **Not yet proven:** nothing of part 1 runs on a node yet: no unit starts the
  program, no polkit rule, no `DRILL` on the claim screen (part 2); the real
  `bootc`, `systemctl` and greenboot paths run only in the CI VM drill
  (part 3).

### Part 2 (in progress): DRILL on the claim screen, the unit and the rule

- **Red** (commit `63518d4`): new tests on refusing stubs (`wants_drill`
  false, `start_update_drill_call` empty): the call's byte-for-byte test, the
  three claim-screen tests in `tests/console_join.rs` and the two bus tests in
  `tests/rename.rs` all FAILED; the 15 earlier console tests passed
  (`04-red-rust.out`).
- **Test change after the red commit, with its reason:**
  `drill_while_joining_or_with_the_identity_lost_starts_nothing` writes the
  household file before marking the node key lost, as the screen's own
  node-key test does: without it the daemon's mark means nothing to the
  screen, and the test failed on its setup, not on the code.
- **Green:** `cargo test --lib start_update_drill` 1 passed; `--test
  console_join` 18 passed; `--test rename drill` 2 passed (`05-green-rust.out`,
  run under `safe-run.sh` with `SAFE_RUN_ALLOW_NO_NAMESPACE=1`); `cargo fmt`,
  `cargo clippy --locked --all-targets -- -D warnings`: clean. `image/tests`:
  924 tests OK; `repo_hygiene.py` and `debt_ratchet.py`: exit 0.
- **What it does:** `DRILL` (any case) on the claim screen, with the identity
  and node key whole and no join open, calls
  `hostname::start_update_drill_now`, which sends exactly
  `StartUnit("rikuri-update-drill.service", "replace")` over the system bus as
  the screen's own user; the screen shows "The update drill is starting", or
  why systemd refused. The unit (`rikuri-update-drill.service`, root, tty1,
  conflicting with the claim screen, starting it again on exit, no
  `[Install]`) runs `update-drill menu`; the polkit rule
  (`50-rikuri-update-drill.rules`) lets only `rikuri-control` start only that
  unit.
- **Still to do in part 2 (done 2026-12-18, second session, below):** `check_image_root.py` rules and tests for the
  unit and the rule (as the hostname rule has); hand mutants of the Rust
  change; `DRILL` is deliberately not advertised on the screen (the runbook
  tells the owner), to be listed under "please confirm".

### Part 2, completed: the image checker's rules

- **Red** (commit `ca3d4b3`): `UpdateDrill` in
  `image/tests/test_check_image_root.py` on a stub `check_update_drill` that
  finds nothing (wired into `check_root`) and an empty `DRILL_RULE_LINES`:
  `Ran 8 tests`, `FAILED (failures=28)`; every other `image/tests` test passed
  (`06-red-checker.out`).
- **Green** (commit `9265aa2`): `check_update_drill` holds the program
  (executable, not a link), the unit as a closed world (exact keys, no
  `[Install]`, no override or drop-in), no link to the unit in any
  `.wants`/`.requires`/`.upholds` folder of any unit directory, a unit
  directory that is a link or not a folder as a finding (never a silent
  pass), and the polkit rule's exact lines with no `/etc` override:
  `Ran 8 tests`, `OK` (`07-green-checker.out`); all of `image/tests`: 932 OK.
- **Test changes after the red commit, with their reasons:** the unit-folder
  link/file case was added with the code that finds it (a closed-world gap I
  found while writing it); `Conflicts=rikuri-smoke.service` was added after
  the hand mutant `unit-no-conflicts` survived (the test only removed the
  line). No assertion was loosened.
- **Hand mutants** (`part2-mutants.sh`, `08-mutants-part2.out`; re-runs in
  `part2b-3-mutants.sh`, `10-mutants-part2b-3.out`): checker 14 of 14 caught
  after the re-runs; the first run's `link-dir-followed` was **invalid** (its
  old text also occurs in `check_mdns_links`, line 921, which `mutate.sh`
  mutated instead, as the first match), re-run with the drill's own context:
  caught. Rust (strict: a compile error is not a catch, a timeout is):
  14 of 14 caught after one repair: `call-uid-zero` (the bus call
  authenticating as uid 0 instead of the caller's) survived because
  `safe-run.sh` runs the tests as uid 0 in its namespace, so the test that
  compares with `own_uid()` cannot tell them apart;
  `the_drill_start_authenticates_as_the_given_user` (`tests/rename.rs`) now
  calls `start_update_drill` with uid 1000 and checks the bus saw 1000:
  caught on the re-run.

### Part 3: the CI VM drill drives the menu; the runbook

- **Design: keys on the VM's keyboard, not the serial port.** The menu reads
  tty1, as on the N150. The drill's VM gets a QMP monitor socket of its own
  for each start (`-qmp unix:<workdir>/qmp-<n>.sock,server=on,wait=off`,
  handed to the runner's user like the console socket), and
  `Drill.press` sends one `send-key` per character (`qmp_keys`: letters,
  digits, `.`, `-`, `_`, space, Enter; any other character is refused, never
  dropped). It reads the screen from `/dev/vcs1` over the drill's SSH, as the
  claim screen's check already does.
- **The case:** `Drill.update_drill`, last of all (after `rename`), runs
  `FAIL-APPLY` exactly as the runbook tells the owner: `DRILL` on the claim
  screen (and the unit must then be active), `FAIL-APPLY`, the signed
  release case 5 staged (`44.20261029.1`, a release the node's policy
  admits), `START`; after the boot: the node on the installed image, the
  recorded cause `clean`, "was never applied" in the journal and a new line
  in the unapplied-update record; then `DRILL` again must show the cause and
  the booted image's digest (`drill_reports`), and `EXIT` must leave. Three
  new expected checks; the drill fails without any of them.
- **Red** (not committed separately; run against stubs in the working tree,
  then replaced: an oversight, recorded here as AGENTS.md §5 allows for a new
  feature): `UpdateDrillMenu` `FAILED (failures=8, errors=1)`
  (`09-red-vm-drill.out`).
- **Green:** `image/tests` 938 OK.
- **Test change after the red run, with its reason:** `StartVm`'s chown list
  now expects each start's QMP socket handed to the runner's user (start_vm
  does one more chown per start); the console's chown and its order after
  QEMU are still asserted, and the new chowns too.
- **Hand mutants** (`part2b-3-mutants.sh`, `10-mutants-part2b-3.out`; re-runs
  in `part4-mutants.sh`/`13-mutants-part4.out` and `part4b-mutants.sh`/
  `14-mutants-part4b.out`): 14 mutants of the QMP argument, the key map and
  `drill_reports`, and the expected set: 12 caught at once; `report-cause-prefix`
  (the cause not checked as a whole word) and `report-none-digest` (an unknown
  digest matching an empty one) survived, and two assertions were added for
  them: both caught on the re-run. `Drill.press`, the QMP client, got a test
  against a stand-in monitor on a real Unix socket (the exchange, a refusal, a
  closed monitor, a character with no key); its mutants: error ignored,
  closed monitor ignored, no `qmp_capabilities`: 3 of 3 caught. Two were not
  run, with reasons: skipping QEMU's greeting is equivalent (the reply loop
  skips every line without `return` or `error`, the greeting included);
  returning on the first line of any kind leaves replies unread but cannot
  reorder keys (QMP runs commands in order), and a stand-in cannot see it
  without timing.
- **The runbook** `docs/runbooks/n150-update-drill.md`: one section per case,
  each with what to type, when to pull the power and the expected two lines.
  Only `FAIL-APPLY` is proven through the menu by CI; the runbook says which
  parts are not yet seen on the N150 (the claim screen may draw over
  `CUT-BOOT`'s cue: the runbook tells the owner to cut within ten minutes of
  the restart anyway, inside the hold's 600 s).
- **Not yet proven:** the VM drill's run on this branch (image.yml, job
  drill, on the PR): the menu's three checks exist only as code until that
  run shows them; `CUT-APPLY`, `CUT-BOOT` and `BROKEN` through the menu are
  the owner's N150 run.

### Part 4: a publish of kind drill-broken

- **Design:** `publish.yml` takes one `workflow_dispatch` input, `kind`
  (`release`, the default, or `drill-broken`), passed to steps only through
  the environment or an `if:`. With `drill-broken`, after the build, check,
  proof and VM drill of the normal image, one step builds the broken image
  `FROM` it in an empty context (`publish.py broken`: the CI drill's own
  `containerfile_broken`, a required greenboot check that always fails,
  label `rikuri.drill=broken`), checks the label, and records its ID as the
  image built, so the push's ID check covers it; the tag is
  `drill-broken-<fixed tag>` (`publish.py tag --kind`), signed and read
  anonymously by the same jobs; the `iso` job runs only for `release`, so no
  install stick is ever made of it. `published_tag` admits a fixed tag or
  `drill-broken-` + a fixed tag, nothing else.
- **Red** (commit `e65a864`): `DrillBroken` in `image/tests/test_publish.py`
  on stubs that raise: `FAILED (errors=4)` (`11-red-publish.out`).
- **Control test changes (owner-approved control change, directive 4), with
  reasons:** `scripts/quality/tests/test_workflows.py`:
  `test_started_only_by_hand` now pins the one input exactly;
  `test_every_job_runs_only_on_main` pins `iso`'s `if:` with `inputs.kind ==
  'release'`; `test_every_os_image_build_is_the_root_context...` admits
  exactly one other build line, the broken image's, only in `publish.yml`;
  new `test_the_kind_reaches_a_step_only_through_the_environment` pins every
  use of `inputs.` and the broken step's order (after the drill, before the
  push) and its ID record. `Ran 78 tests`, OK.
- **Not yet proven:** a publish run of kind `drill-broken` (the owner starts
  publishes; this change runs none).
- **Hand mutants** (`part4-mutants.sh`, `13-mutants-part4.out`;
  `part4b-mutants.sh`, `14-mutants-part4b.out`): `publish.py` 12 mutants (the
  kind check, the prefix, the tag check, `published_tag`, the base name check
  and its anchor, `--kind` required, sign and read with the drill-broken tag):
  11 caught at once; `kind-unchecked-tag` (a kind naming an unchecked tag)
  survived, a test was added, caught on the re-run. `publish.yml` 6 mutants
  against the shape tests (the `iso` condition dropped, the input inlined in
  a script, the broken step always on, its ID not recorded, the repository
  as its context, a second input): 6 of 6 caught.

### The local gate

- `RIKURI_UI_LOCAL=1 scripts/quality/full-gate.sh` at `7ed2678` plus the
  mutant-result commit (no code change between) on this server (no live
  node): **all 11 steps passed**, exit 0; the advisory-audit step warned that
  it had no token to read the last run (it never fails the gate)
  (`15-full-gate.out`, the step lines and every test summary). CI's
  `Full gate (Ubuntu)` remains the reference run.

### Verifier round 1 and repair 1

- **Round 1:** FAIL at `f00da7c` (openai-codex/gpt-5.6-sol,
  `~/reviews/rikurinode/pr229-f00da7cb4-r1.md`). One Important finding, one
  nit. Repairs used after this: 1 of 2; review rounds: 1 of 2.
- **I1 (VM drill red after EXIT): fixed.** CI's drill (image.yml run
  50355141039) passed the menu's first three checks, then timed out after
  120 s waiting for "Left the drill" on tty1. Its saved screen
  (`12-update-drill-tty1.out` in that run's artifacts) shows the claim
  screen back ("Rikuri Node ... This node has an owner"): the menu did
  leave, but the unit's `TTYVTDisallocate=yes` clears tty1 as the program
  ends and `ExecStopPost` starts the claim screen at once, so the goodbye
  line is never left on the screen. The runbook already says "the claim
  screen comes back"; the product code is unchanged. The VM step's wrong
  assertion was replaced by a stronger one, a fourth expected check, "the
  update drill's EXIT brings the claim screen back": tty1 shows the claim
  screen and not the menu, `rikuri-update-drill.service` is `inactive` (not
  `failed`), `rikuri-claim-screen.service` is `active`, and this boot's
  journal of the drill unit has `update-drill: left the drill; nothing
  changed` (`drill_left` in `vm_drill.py`; the four answers are kept as
  `12-update-drill-exit.out`).
  - **Test changes, with reasons:** `test_vm_drill.py` adds
    `test_leaving_the_menu_is_the_claim_screen_back_and_the_drill_logged_and_stopped`
    and the new check in `EXPECTED`'s two pins. Nothing was loosened: the
    old wait asked for a line the screen cannot hold; the new check asks
    for four observed facts instead of one.
  - **Red** (commit `c7f2398`, `drill_left` a stub that refuses): 3
    failures (`16-red-repair1.out`). **Green** (`0df4bcb`):
    `safe-run.sh python3 -m unittest image.tests.test_vm_drill`, `Ran 270
    tests`, OK.
  - **Hand mutants** (`repair1-mutants.sh`, `17-mutants-repair1.out`): 10
    of 10 caught (each of the five conditions dropped or loosened, the
    `strip()`s, `and`→`or`, the check removed from `EXPECTED`).
  - **Not yet proven:** the new check in the real VM; CI's drill run on the
    repaired head shows it.
  - **Local gate:** `RIKURI_UI_LOCAL=1 scripts/quality/full-gate.sh` at
    `b4b1aff` (repair 1 and this record), on this server: **all 11 steps
    passed**, exit 0 (`18-full-gate-repair1.out`). CI's `Full gate (Ubuntu)`
    remains the reference run.
- **Nit 1 (`start_drill` mutant survives in CI's changed-lines run): not
  fixed here**; it needs a control change, put to the owner as "Please
  confirm" item 7.

### Repair 2 (the new check's own harness bug, before round 2)

- **CI's drill at `9a48459`** (image.yml run 50366160932): the menu's first
  three checks passed again, and the new EXIT check failed on a harness
  bug, not on the node. Its saved answers (`12-update-drill-exit.out` in
  that run's artifacts) show the claim screen back on tty1,
  `rikuri-claim-screen.service` `active`, and the journal lines
  `update-drill: left the drill; nothing changed` then
  `rikuri-update-drill.service: Deactivated successfully`; only the drill
  unit's state read as empty, because `systemctl is-active` exits 3 for an
  inactive unit and `Drill.vm` answers None for any non-zero exit.
- **Fix:** the states are read with `systemctl show -p ActiveState --value`,
  which exits 0 for a stopped unit, in a new `Drill.exit_seen`; the check
  itself (`drill_left`) is unchanged.
- **Test change, with reason:** `test_vm_drill.py` adds
  `test_the_states_after_exit_are_read_with_a_command_that_answers_for_a_stopped_unit`,
  a stand-in `vm` that answers as the VM's systemctl does (is-active: no
  answer for a stopped unit). Nothing was loosened.
- **Red** (commit `4fee68c`): `['', 'active'] != ['inactive', 'active']`,
  1 failure (`19-red-repair2.out`). **Green:** `Ran 271 tests`, OK.
- **Hand mutants** (`repair2-mutants.sh`, `20-mutants-repair2.out`): 5 of 5
  caught (`is-active` back, the two units swapped either way, the journal
  of another unit, no screen read).
- **Repairs used:** 2 of 2. A further failure of this check is `BLOCKED`.
- **Local gate** at `ad5275d`: all 11 steps passed, exit 0 (`21-full-gate-repair2.out`).
- **Not yet proven:** the check in the real VM at the repaired head.
  (Now proven: see round 2 below.)

### Verifier round 2

- **Round 2:** PASS at `fbcf224` (openai-codex/gpt-5.6-sol, base `8e63949`,
  `~/reviews/rikurinode/pr229-fbcf224a6-r2.md`). Review rounds used: 2 of
  2; repairs used: 2 of 2.
- **I1: closed.** CI's VM drill at the repaired head (image.yml run
  50372604769, job "Boot the image in a VM and run the rollback drill",
  pass, 16m12s) printed `vm-drill: PASS the update drill's EXIT brings the
  claim screen back: tty1: Rikuri Node ...; drill unit: inactive; claim
  screen: active; journal: rikuri-update-drill.service: Deactivated
  successfully`.
- **`Full gate (Ubuntu)`** at `fbcf224`: pass (run 50372604713).
- **Nit 1 (the `start_drill -> Ok(())` mutant in `main.rs`): open, for the
  owner.** CI's `Rust mutants (changed lines)` (run 50372606058) is still
  red on that one mutant alone; no new survivor. The reviewer rates it a
  nit: the VM drill exercises that bridge. Killing it in `cargo test` is not
  possible; the choice is "Please confirm" item 7 (approve a fifth
  `exclude_re` entry in `control-plane/.cargo/mutants.toml` as a follow-up,
  merge with that check red, or another design).
- **Reviewer's local note:** its own Rust mutation rerun was blocked by the
  one-shot approval policy (a scratch cleanup command); it relied on CI's
  run at the same head, as above.
- **Status:** ready for the owner's merge (high-risk). Only this record
  changed after the PASS.

## Time used

Two conductor sessions on 2026-12-18 (the first built parts 1 and 2's Rust;
the second, about 40 minutes, the rest).
