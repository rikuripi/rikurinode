# Runbook — the N150's update drill, from the node's own screen

Who: the owner. Where: at the N150, with its screen and keyboard; no command
line and no other computer. How long: about an hour for the four cases. What
it does: makes the node update, cuts or breaks that update on purpose, and
shows what the node recorded afterwards, so you see with your own eyes that a
bad or interrupted update never leaves the node broken. This is the update
part of stage 1's drill (platform plan §4.1); running it is your step, and
stage 1 closes only when you have run it and say so (owner directive 5,
2026-12-11).

Owner directive 4 (2026-12-11), option A. Record:
`docs/build-records/2026-12-18-n150-update-drill-menu.md`. The two-node case
named in that directive is not here: the owner's scope direction of
2026-12-17 makes stage 1 one node, so there is no second node to power off.

## Before you start

- The node is installed and its claim screen shows on its monitor
  (`docs/runbooks/install-node.md`).
- A network cable from the N150 to your router: every case except leaving
  the drill downloads a release from `ghcr.io/rikuripi/rikurinode`.
- The name of a published release other than the one installed (GitHub,
  **Actions**, **Publish the OS image**: each run's summary shows its name,
  for example `44.20261029.1`). For the last case, the name of a deliberately
  broken release, which starts with `drill-broken-`.
- Write down, after each case, the two lines the screen shows (below). They
  are the drill's evidence.

**Anyone at the node's keyboard can run this drill**, and it can switch the
node to any signed release, an older one included. Run it only on a node
whose keyboard you control.

## How the menu works

1. On the claim screen, type `DRILL` and press Enter. The screen says "The
   update drill is starting", then the drill's menu replaces it.
2. The menu's top lines are always what the node recorded:
   - **Why the node last restarted:** the cause it worked out at this boot
     (`clean`, `power-cut`, `update-applied`, `rolled-back`, and others);
   - **booted / staged / rollback:** the release the node runs now, an update
     waiting for the next restart, and the release a rollback would go back
     to.
3. Type one case word (below) and press Enter; then the release name; then
   `START`. Every word must be typed exactly, in capitals. Enter alone, or
   any other word, does nothing. `EXIT` at any step leaves the drill and
   changes nothing; the claim screen comes back.
4. If a step fails (no network, a name that is not published, a release the
   node's signature policy refuses), the screen says **THE DRILL STOPPED**
   and why; nothing more is done, and the menu comes back.
5. After each case's restart, type `DRILL` again to read the top lines, write
   them down, then type `EXIT`.

## Case 1: `CUT-APPLY`, a power cut while the update is applied

1. `DRILL`, then `CUT-APPLY`, then a release name, then `START`.
2. The node downloads the release (this can take several minutes) and
   restarts. During the shutdown the screen shows
   **PULL THE POWER CABLE NOW**. Pull it, wait ten seconds, put it back.
   The node then waits four minutes before applying the update, so you have
   time; if you do nothing, it applies the update after the wait.
3. Expected after the power comes back: **Why the node last restarted:
   power-cut**, and **booted** is the release you had before: the update was
   never applied.

## Case 2: `CUT-BOOT`, a power cut while the new release first boots

1. `DRILL`, then `CUT-BOOT`, then a release name, then `START`.
2. The node downloads the release and restarts into it. Early in that first
   boot the screen shows **UPDATE DRILL: the new image's first boot is held.
   PULL THE POWER CABLE NOW.** Pull it, wait ten seconds, put it back.
   Not yet seen on the N150: the claim screen may draw over that message. If
   the claim screen appears instead, pull the power within ten minutes of the
   restart anyway: the hold keeps the new release's first check waiting for
   ten minutes, then gives up, says so, and lets the boot continue.
3. At the next boot the hold sees the power came back, removes itself and
   the boot goes on.
4. Expected: **Why the node last restarted: power-cut**, and **booted** is
   the new release: a first power cut during a new release's trial is given
   back and does not count against it (D22, clarified 2026-11-20).

## Case 3: `FAIL-APPLY`, an update that fails to apply

1. `DRILL`, then `FAIL-APPLY`, then a release name, then `START`.
2. The node downloads the release and restarts; applying it fails on
   purpose during the shutdown. No power cut is needed.
3. Expected: **Why the node last restarted: clean**, and **booted** is the
   release you had before. The CI drill runs this case through this menu on
   every image change (`image/drill/vm_drill.py`, `update_drill`).

## Case 4: `BROKEN`, a deliberately broken update rolls back by itself

1. `DRILL`, then `BROKEN`, then the broken release's name (it must start with
   `drill-broken-`; the other cases refuse such a name, and this case takes
   no other), then `START`. The broken release is made by a publish of kind
   **drill-broken** (`docs/runbooks/publish-os-image.md`, "The update drill's
   broken image").
2. The node downloads it and restarts into it. The broken release's required
   health check fails, so the node restarts a few times on its own and then
   goes back to the release you had. This can take ten minutes. Do not touch
   the power.
3. Expected: **Why the node last restarted: rolled-back**, **booted** is the
   release you had before, and **rollback** names the broken release.

## When something else happens

Write down the top lines and what the screen said, and stop. Do not repeat a
case to make it pass. A different cause, or a node that does not come back
within twenty minutes, is the drill's finding: bring the notes to the Hermes
chat, and stage 1 stays open.
