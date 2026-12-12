# Build Record — the setup screen is the first thing the node's monitor shows (tty1)

| | |
|---|---|
| **Date** | 2026-12-12 |
| **Author / session** | Claude (Hermes conductor, unattended build session) |
| **Branch** | `image/setup-screen-tty1` from `origin/main` at `8bd448e` (worktree `~/wt/rikurinode-setup-screen-tty1`) |
| **Commits** | see the evidence log |
| **Status** | IN PROGRESS |
| **Change type** | feature (image and console) |

## Task Contract

1. **Outcome:** after the installed node starts, its monitor shows the setup screen by itself (address, CA fingerprint, "Enter for a claim code", "type JOIN to join your household"), with no Ctrl+Alt+F2 and no login prompt nobody can use; the installer's last screen says so in one line.
2. **Scope:** owner directive 11 (2026-12-11), done as its own task right after household task 3 (PR #220, merged 2026-12-12T16:34:11Z). High-risk (image and console; the owner merges). Files:
   - `image/rootfs/usr/lib/systemd/system/rikuri-claim-screen.service`: `TTYPath=/dev/tty1`;
   - `image/rootfs/usr/lib/systemd/system/{getty,autovt,kmsconvt}@tty1.service`: masked (links to `/dev/null`), so no login takes tty1 (the kmscon lesson, `2026-11-04-installer-kmscon.md`); the tty2 masks stay, so no login appears where the old instructions pointed either (the directive: no way to a console login is added; none exists today);
   - `image/check_image_root.py` and its tests; `image/drill/vm_drill.py` (reads `/dev/vcs1`, and checks in a real boot that no login service started on tty1) and its tests;
   - `image/installer/rikuri_install.py`: the INSTALLED message gains one line; its test;
   - every text that sends the owner to Ctrl+Alt+F2 (the screen's own footer, the daemon's messages, greenboot's, the web pages' hints, README, `docs/runbooks/install-node.md`), changed to "the node's screen";
   - `docs/architecture/household-https-plan.md` §8: task 3's row marked merged.
   - **Not included:** the two lines the directive's "one page" also names that the screen does not show today, `rikurisetup.local` and the node key's fingerprint, unless this session's budget allows them (see "Not done" at the end, which says which); the device-class measurement; tasks 4 to 6.
3. **Done when:** red tests first (`image/tests`, the console's Rust tests) and then green; the image root check refuses a claim screen on another tty and a tty1 login not masked; CI's OS image workflow on the PR boots the image in a VM and shows the claim screen running on tty1 with the node's address in `/dev/vcs1` and no login service started on tty1; the local full gate passes; `Full gate (Ubuntu)` on the PR.
4. **Authority:** files above; the repo's quality scripts, Docker only through them; Git on this branch, push, a draft PR. No new dependency. The verifier runs afterwards, by the conductor.
5. **Limits:** one task; at most two repair cycles and two review rounds; 90 minutes this session.

## 0. Intent

- [x] Problem (owner, 2026-12-11, directive 11): "the node's setup screen must be what the monitor shows by itself after the installed node starts: no Ctrl+Alt+F2. Today tty1 shows a login prompt nobody can use and the claim screen is on tty2."
- [x] Owner approved the intent: directive 11, "do it as its own task right after household task 3".

## Evidence log
