# Runbook — time the password check on the N150 (argon2id probe)

Who: the owner. Where: the Mac (to make a stick) and the N150 with its screen
and keyboard. How long: about 20 minutes, most of it writing the stick. What it
does: starts the N150 from a Fedora live stick for a few minutes and times the
password derivation that the household trust-model redo proposes
(`docs/architecture/household-https-plan.md` §11 R1: argon2id, 256 MiB, 3
passes, 1 lane; and 128 MiB for comparison). Nothing on the N150's disk changes,
and the node starts as before afterwards.

Why a live stick: the installed node has no command line and no login (by
design, D11), so the probe cannot run on the node's own screen. A Fedora live
stick runs on the same processor and memory, and already has the two tools the
probe needs (`python3` and the `openssl` command, OpenSSL 3.2 or later); nothing
is installed. Record: `docs/build-records/2026-12-16-household-trust-redo.md`.

## Rules

- **Only on the N150 that runs the new Rikuri Node** (or nothing). Never on the
  computer that runs your live Bitcoin node: starting from a stick stops
  everything that runs on that machine until you restart it.
- At Fedora's welcome screen, choose to **try** Fedora. Never choose
  **Install**: that would erase the N150's disk.
- Keep Secure Boot on. Fedora's live stick starts with it on.
- If any step says something this runbook does not show, stop, take a photo of
  the screen, and send it.

## Steps

1. **Make the stick.** On the Mac, open Fedora Media Writer (the tool from
   `install-node.md` §2), choose **Fedora Workstation** (the current version),
   and write it to a USB stick of 4 GB or more. This erases the stick: use a
   spare one, not the node's install stick (or write the install stick again
   later).
2. **Connect the N150 to the network** with its cable to your router (the probe
   file is downloaded from GitHub).
3. **Start the N150 from the stick.** With the N150 off, plug in the stick,
   power it on and press the boot-menu key straight away, several times
   (usually **F7**, **F11** or **F12**, sometimes **Esc**). Choose the stick; if
   it is listed twice, the one that starts with **UEFI**. At Fedora's first
   menu choose the first entry, **Start Fedora-Workstation-Live …**. Expected: after a minute or
   two, a Fedora desktop with a welcome window. Choose **Try Fedora** (or
   **Skip** / **Not now**), never **Install**.
4. **Open a terminal.** Press the Windows (Super) key, type `Terminal`, press
   Enter. A window with a prompt such as `liveuser@localhost-live:~$` opens.
5. **Fetch and check the probe.** Type these two lines (or open this runbook in
   the live stick's Firefox, copy them, and paste with Ctrl+Shift+V), pressing
   Enter after each:

   ```text
   curl -fsSLO https://raw.githubusercontent.com/rikuripi/rikurinode/plan/household-trust-redo/docs/build-records/evidence/2026-12-16-household-trust-redo/argon2_timing.py
   sha256sum argon2_timing.py
   ```

   Expected: the second line prints exactly
   `a0577684d5a971bd797e1ac753bb7a52969547e41d49e73099ad7b851944ab37  argon2_timing.py`.
   If it prints anything else, or `curl` prints an error, stop and send a photo:
   do not run the file.
6. **Run it.** Type `python3 argon2_timing.py` and press Enter. It runs six
   derivations, each a few seconds, and needs no password and no root. Expected:
   lines like

   ```text
   argon2id 256 MiB, 3 passes, 1 lane, 1 thread:
     derivation 1: 2.345 s, peak memory 263 MiB, output as the crate's
   ...
     best ... s, slowest ... s
   argon2id 128 MiB, 3 passes, 1 lane, 1 thread:
   ...
   done: send every line above back
   ```

   (the times above are placeholders; your N150's are the result). A line
   starting `FAILED:` is a result too: send it.
7. **Send the result back:** a photo of the terminal showing every line from
   `argon2id timing probe` to `done` (or to `FAILED`).
8. **Return the N150 to the node.** Click the top-right corner of the screen,
   the power symbol, **Power Off**. Take the stick out, then power the N150 on.
   Expected: it starts to the node's own screen as before.

## What the probe proves, and what it does not

- Each derivation's output is checked against the answer the control plane's
  pinned crate (`argon2 =0.6.0`) gives for the same test word, salt and cost, so
  the time shown is for exactly the proposed derivation. A mismatch prints
  `FAILED`.
- It times OpenSSL's argon2id code, not the crate's. On the agent server the
  crate was about 1.3 to 1.4 times faster than OpenSSL at 256 MiB (record's
  evidence log), so the N150's OpenSSL figure is an upper estimate for the node;
  the node's own figure is still read from its screen when the sealed file is
  built (§11 R1, "Runtime truth").
- The probe's 32-byte output (the design uses 64) changes only the last small
  hashing step, not the time measured.
- Not run on the N150 by the agent: it has no access to it. The agent ran it on
  its own server, including its failure cases (record's evidence log).
