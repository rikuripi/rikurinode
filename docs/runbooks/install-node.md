# Runbook — install the node on the N150 from the USB stick

Who: the owner. Where: a Mac (or any computer) to make the stick, then the
N150 with a screen and a keyboard; no command line on the N150. How long: about
half an hour. What it does: writes the install stick of one published release
onto a USB stick, then, on the N150, erases its one internal disk and installs
the node from the stick, with no network. The installed node updates from
`ghcr.io/rikuripi/rikurinode` under that release's fixed name.
**Everything on the N150's internal disk is lost.**

Stage 1 changes 5b, 5c.1, 5c.2 and 5c.3a. The node's screen keeps a login
prompt nobody can use; a second screen, the claim screen, shows the node's
address, its certificate fingerprint and a claim code; and a browser on the
same network opens the node's first setup pages: one that installs the node's
certificate, then a private page where you check that fingerprint. Claiming
the node with the code comes with a later update (5c.3b): that is the expected
result. Workflow:
`.github/workflows/publish.yml`, job **Build the USB installer from the signed
digest, with no credential**; records:
`docs/build-records/2026-10-29-install-media.md`,
`docs/build-records/2026-11-06-5c1-control-plane-on-node.md`,
`docs/build-records/2026-11-10-5c2-names-and-mdns.md`,
`docs/build-records/2026-11-11-5c3a-ui-pipeline.md`.

## What you need

- A USB stick of 8 GB or more. Writing the install stick erases it.
- The N150 with a screen and a keyboard. Unplug USB drives and memory cards
  other than the stick. The installer never offers a USB or removable disk.
  A memory card in a built-in card reader can look like an internal disk to
  it, and would then be listed by number: take any card out first.
  If the N150 has more than one internal disk (for example a built-in 64 GB
  eMMC and an SSD), it lists them and you pick one.
- No network cable is needed on the N150.
- For setup afterwards, a network cable from the N150 to your router, or to
  the internet provider's combined modem and router box. Not to a bare modem
  (or a box set to bridge mode): a bare modem puts the node directly on the
  internet, and phones and computers on your Wi-Fi cannot reach it.

## 1. Get the install stick's file

Each publish (`docs/runbooks/publish-os-image.md`) keeps it for 90 days.

1. On GitHub, open the repository's **Actions** tab, then **Publish the OS image**, then the run to install.
2. Its summary shows **Install media: rikuri-node-&lt;name&gt;.iso** and its SHA-256. Under **Artifacts**, download **install-media**. It is a zip file of about 1 GB, holding the `.iso` and its `.sha256`.
3. Unzip it, then check the file. In Terminal.app, with the name the run shows:

   ```bash
   cd ~/Downloads/install-media && shasum -a 256 -c rikuri-node-<name>.iso.sha256
   ```

   It must say `rikuri-node-<name>.iso: OK`. Any other answer: delete the folder and download it again. Never write a file that did not say OK.

## 2. Write the USB stick

Use Fedora Media Writer (Fedora's own tool, free, from `fedoraproject.org/workstation/download`). It writes only to removable drives, so it cannot erase the Mac's disk by mistake.

1. Plug in the USB stick, and open Fedora Media Writer.
2. Choose **Select .iso file**, then the `rikuri-node-<name>.iso` you checked.
3. Choose the USB stick, then **Write**. Enter the Mac's password if it asks. Wait until it says it is finished.
4. Eject the stick.

If Fedora Media Writer will not install or open on the Mac (seen 2026-11-26), write the stick from Terminal.app instead. This way has no guard of its own, so follow each step exactly:

1. Plug in the USB stick, and unplug every other USB drive. In Terminal.app, list the external disks only:

   ```bash
   diskutil list external physical
   ```

   It must show exactly one disk, and its size must match the stick (a 64 GB stick shows about 61.5 GB). Note its name, such as `/dev/disk8`. If it shows another disk, or none, stop and report it.
2. With that number in place of 8 in all three commands: unmount the stick, then write it, then eject it. The write first checks the disk is external and stops otherwise; it asks for the Mac's password and takes a few minutes, ending with a line about `bytes transferred`:

   ```bash
   diskutil unmountDisk /dev/disk8
   ```

   ```bash
   diskutil info disk8 | grep -qE 'Device Location: +External' && sudo dd if="$HOME/Downloads/install-media/rikuri-node-<name>.iso" of=/dev/rdisk8 bs=4m status=progress || echo "STOPPED: disk8 is not an external disk, or the write failed"
   ```

   ```bash
   diskutil eject /dev/disk8
   ```

3. If the Mac says the disk is not readable, choose **Ignore**: the Mac cannot read the installer's format, which is expected.

## 3. Install on the N150

1. With the N150 off, plug in the stick, the screen and the keyboard.
2. Power it on and press the boot-menu key straight away, several times. On N150 mini PCs it is usually **F7**, **F11** or **F12** (sometimes **Esc**). Choose the USB stick; if it is listed twice, choose the one that starts with **UEFI**.
   - If the machine says the stick is not trusted, or shows a **Secure Boot** error: stop, note the exact words or take a photo, and report it. Keep Secure Boot on: the node needs it (owner, 2026-12-07).
   - Before this install, the N150's firmware must have **CSM** off, **Secure Boot** on and its **TPM 2.0** on (owner, 2026-12-07; on the owner's N150 all three are set). Keep them so afterwards: the node's disk is to be locked to them. If the installer says one is off, it erases nothing and says how to turn it on; see "When it stops".
3. A menu shows **Install Rikuri Node** for one second, then text scrolls. After about a minute the installer starts.
   - **If the N150 has more than one internal disk,** it lists them first, numbered:

     ```
     Rikuri Node installer
     This machine has more than one internal disk. Pick the one for the node; everything on it will be lost:
       1) <model>, 63 GB, serial <serial> (/dev/mmcblk0)
       2) <model>, 2000 GB, serial <serial> (/dev/nvme0n1)
     Type the number of the disk to erase and press Enter. Anything else stops:
     ```

     Type the number of the disk for the node (the large SSD, by its size) and press Enter. Anything else erases nothing and stops. The installer then names that one disk and asks for `ERASE`, as below.
   - With one internal disk, it shows that disk straight away:

   ```
   Rikuri Node installer
   This disk will be erased, and everything on it lost:
     <model>, <size> GB, serial <serial> (/dev/<name>)
   Type ERASE and press Enter to erase it and install Rikuri Node. Anything else stops:
   ```

4. Check that the model and size are the disk you mean. If they are not, or you are unsure, press Enter: nothing is erased, and the next line asks you to press Enter again to power off.
5. Type `ERASE` in capitals and press Enter. Nothing is erased yet: the installer first shows the disk's **recovery passphrase**, once, as eight groups of eight small letters joined by dashes, for example `cbdefghi-jklnrtuv-…`.
   - Write it down on paper, exactly, dashes included, and keep the paper somewhere safe, away from the node (not taped to it). It is shown only this once and is never stored anywhere you can read it later. You need it if the machine's firmware settings are changed, or the disk is moved to another machine: without it, nothing on the disk can be read. (The installer locks the disk to this machine's TPM, so the node starts on its own; until the node's first start re-locks it to the Secure Boot state, a later step not built yet, the disk opens in this machine whatever starts it, so no node is installed for real before that step.)
   - It then asks you to type it back. Type it as you wrote it, from the paper, and press Enter. If it does not match, it says so and asks again; check the paper against the screen. Pressing Enter alone stops, with nothing erased.
   - Once it matches, it says **Installing** and takes a few minutes. Do not power off.
6. When it says **Rikuri Node is installed. This machine powers off in 15 seconds.**, wait: the N150 powers off by itself, and the screen goes dark. The same message says that once the node has started, its screen shows everything needed to set it up.
   - Just above it, the installer says **The firmware starts the node's disk first: boot entry Boot0004 "Fedora".** (the number may differ). It read the N150's boot settings back after the install: the node's disk is option 1, and every other option is kept, in its old order. If the node's entry was missing or behind another, the installer added it or moved it first itself.
   - If instead it says **Rikuri Node is installed, but this machine may not start it by itself:**, the node is installed, but the installer could not make, or could not see, the node's disk first in the firmware's boot order. The line under it says which (the firmware has no entry for the disk, does not start it first, refused the change, or could not be read), and the next one says what to set. Write that down, press Enter to power off, then set it as in "When the node does not start" below.
7. Take the USB stick out, then press the N150's power button.
   - If you power it on with the stick still in, many machines start from it again and the installer appears again, as if nothing happened. The node is installed: press Enter at the installer's question (nothing is erased), then Enter again to power off; take the stick out, and power on.
   - If the firmware says it has no boot device, or the screen keeps flashing a page that asks for **Enter** or **Esc**, follow "When the node does not start" below.
8. The N150 now starts from its own disk. After a minute or so the screen shows the node's own screen, **Rikuri Node** at the top, by itself: no keys to press and no login. There is no login on the node's screen at all; the node is set up from a browser, from step 10 on.
9. Read the node's screen:
   - **Address**: the node's address on your network, such as `http://192.168.1.20`. If it says **none yet**, connect the N150 to your router with a network cable; press Enter to look again. Use your router or the internet provider's combined modem and router box, never a bare modem or a box in bridge mode: there the node sits directly on the internet, and your phone on Wi-Fi cannot reach it.
   - The node also answers by name: on a phone or computer on the same network, `http://rikurisetup.local` reaches it as well as the address does. Some networks and some phones do not find `.local` names; the address always works. If the router later gives the node another address, the screen shows it when you press Enter, and the node follows it by itself within a minute.
   - **Certificate fingerprint**: two lines of letters and numbers in pairs, such as `CE:1E:B9:…`. In step 11 your browser shows the node's fingerprint; it must be the same. It is **not** the claim code: compare it, never type it.
   - **Press Enter to show a claim code.** Enter shows a code such as `K7QM-4XD9-TR`. Whoever types it on the setup page first becomes the node's owner, so show it only to yourself. It lasts 24 hours and works once; Enter again replaces it, and the old one stops working. Once the node is claimed, Enter shows no code.
   - Leave the N150 on for the next steps.
10. On a phone or computer on the same network, open the address the claim screen shows (or `http://rikurisetup.local`). The page **Let's make this connection private** opens. Pick your device if it did not guess it, tap **Download the certificate**, and follow the three steps the page lists for that device; they install **Rikuri Node CA** on that device only. Then tap **Continue securely**.
    - **Chrome on a Mac:** once the certificate is installed, quit Chrome completely with **Cmd+Q** (closing its windows is not enough) and open it again; only then does Chrome trust the node. Safari trusts it at once (seen 2026-12-10).
    - If the browser cannot connect at all, the phone or computer may have joined another network, such as the internet provider's own router beside a mesh. Its address must start like the node's (for the node `192.168.68.57`, the device's starts `192.168.68.`): on a Mac, **System Settings**, **Wi-Fi**, **Details**. Join the network the node is on, and open the address again.
    - If the browser warns that the connection is not private, the certificate is not installed yet, or not trusted: go back and finish the three steps. Do not click past the warning.
    - If the browser skips this page and goes straight to that warning, it remembers the node's address from an earlier test, when the node sent every page on to `https://`. Clear that browser's history and site data for the address (or use a private window), and open it again.
11. The page **The connection is private** opens, with a padlock beside the address. Check the fingerprint of **Rikuri Node CA**, the certificate you installed, as your device shows it, never as a page shows it. The node's screen shows that certificate's fingerprint; the padlock first opens the node's own certificate, which Rikuri Node CA signs and whose fingerprint is different, so go one step up:
    - **On a computer:** click the padlock, open the certificate, go to its chain (**Details** or **Certificate Hierarchy**), pick the top one, **Rikuri Node CA**, and find its **SHA-256** fingerprint.
    - **On iPhone or iPad** (Safari shows no certificate): Settings › General › VPN & Device Management › **Rikuri Node CA** › More Details, and its **SHA-256**.
    - **On Android:** Settings, search for **Trusted credentials**, its **User** tab, **Rikuri Node CA**, and its **SHA-256**.
    - Compare it with the claim screen's. They must match exactly.
    - If they do not match, stop: unplug the node's network cable and report it. Something on your network may be pretending to be the node.
    - The page's **Your node** box says **Waiting to be claimed** and lists the node's names.
12. Only when the fingerprints match, tap **Claim this node**. The page **Claim your node** opens.
    - **Claim code**: press Enter on the node's screen, and type the code it shows: 10 letters and digits, such as `K7QM-4XD9-TR`, never the fingerprint. Capitals or not, with or without the dashes, all work. Press Enter there once: each Enter replaces the code, and only the newest works. If the page says **That is not a claim code**, nothing was sent and no try was spent.
    - **New password**, then **The same password again**: at least 12 characters (the line under the field ticks when it has enough). A few unrelated words, like `harbor violet tractor maple`, are long and easy to remember. **Show passwords** shows what you typed.
    - Write the password down or keep it in a password manager. Nothing can reset it yet: if it is lost, the node cannot be claimed again until a later update brings a reset at the node.
    - Tap **Claim this node**. **This node is yours** opens. Under **What setup still needs** it shows the node's **Node ID** (letters, numbers and dashes, the node's own for its whole life) and each step of setup:
      - **A private connection** and **An owner and a password**: **Done**;
      - **A name for the node**: **Next**, with **Choose its name** (step 13);
      - **Starts again after a power cut**: **Can’t be checked on this machine**, with how to set it (step 15). It never says **Done**: the setting is in the N150's firmware, which the node cannot read;
      - **Bitcoin**, **Lightning** and **Backups**: **Comes with a later update**.
      - A step that says **Couldn’t be read** is not done: report it. Below the list, the page says until when this device stays signed in.
    - If it says the code is not the one the node holds now, type the code on the node's screen now: only the newest code works (each Enter at the node replaces it, and a code lasts 24 hours). After several wrong tries it asks you to wait a number of seconds; the button returns when they are over.
    - If it says the node already has an owner, someone has claimed it. If that was not you, stop: unplug the node's network cable and report it.
13. Tap **Choose its name**. The page **Name your node** opens, with a name already filled in: the first of `rikuri01`, `rikuri02`, … that nothing on your network answers to right now. The node can't see a device that is switched off, or one the network keeps apart (some guest Wi-Fi networks do), and the page says so. Phones and computers will reach the node as that name followed by `.local`.
    - Keep it, or type your own: letters, digits and hyphens, at most 63, not starting or ending with a hyphen. Capitals become small letters.
    - Tap **Name the node**. The page says **Your node is now called rikuri01.local** (or your name), and opens `https://rikuri01.local/signin` by itself; **Go to the node now** does the same at once.
    - Sign in there with your password. The node no longer answers `rikurisetup.local`, and this device was signed in to that old name, so signing in again is expected. The certificate stays trusted: **Rikuri Node CA** signs the new one too.
    - **What setup still needs** now says **A name for the node**: **Done**. The node keeps this name: changing it later comes with a later update.
    - If the page says something on your network already answers to that name, choose another.
    - If the page says every name from rikuri01 to rikuri99 is in use, or that the node couldn't check which names are free, type a name of your own; if renaming then fails, wait a minute and try again.
    - If the new name later opens another device, not the node, that device had the name first but did not answer when the node checked. Use the node's address from its screen, as `https://<address>/signin`, and report it: renaming the node comes with a later update.
    - If the new address does not open ("cannot find" or "server not found"), wait a minute and reload: some phones take a moment to learn a new `.local` name. The node's address on its screen always works, as `https://<address>/signin`.
14. Tap **Sign out**: the page **Sign in to your node** opens. Type the password and tap **Sign in**: **This node is yours** opens again, with the same **Node ID**. Sign out again, then power the N150 off with a short press of its power button.
    - If the sign-in page asks you to wait a number of seconds, wrong passwords were typed, perhaps by something else on your network. The page then shows **Sign-in pass from the node’s screen**. Press Enter on the node's screen: it shows a **Sign-in pass**, 10 letters and digits like the claim code. Type it there with your password and tap **Sign in**: it gets past the wait at once. A pass lasts 15 minutes and works once; each Enter at the node replaces it, and five wrong passwords with it end it. It never replaces the password.
    - The signed-in page's **Connections** card says whether the node turned away or could not take any connection since it started; normally it says every connection was let in. The node keeps at most 32 connections open from one device and 256 in all, so one device cannot crowd out the others. If the card counts connections turned away and the node's pages are slow to open, a device on your network may be opening too many: report it, with the card's words.
    - If the node's pages stop opening and its plain address (`http://<address>`, from the claim screen) says **This node's certificate was lost**, the node lost its certificate authority (for example its storage was damaged) and makes no new one by itself. Do not click past any browser warning. The node's screen says the certificate was lost. If you did not expect this, stop and report it. Otherwise type `NEW` and press Enter: the screen shows the new fingerprint, and the node starts again within a few seconds. On each device, remove the old **Rikuri Node CA**, then install the new one and compare its fingerprint, as in steps 10 and 11. Your password and the node's name stay as they were.
15. Set the N150 to start by itself when power returns, once. Press its power button and, as it starts, press **Delete** several times (on some machines **F2**): its firmware's setup opens (not the boot menu of step 2).
    - On the N150: open **Chipset**, then **PCH-IO**, and set **State After G3** to **S0** (**S5** keeps it off until its button is pressed). Change nothing else.
    - On another machine the setting may be called **Restore on AC Power Loss**, **AC Power Recovery** or **Power On After Power Fail**, under **Advanced**, **Chipset** or **Power**: set it to **Power On** (or **Always On**).
    - Save and exit (often **F10**, then **Yes**). The node starts.
    - To check it: once the node has started, sign in and wait a minute, then unplug its power, wait ten seconds and plug it back in, without pressing its button. It starts by itself: its screen shows `Booting 'Fedora Linux … (IoT Edition) (ostree:0)'`. Sign in: **The last restart** says power was lost.
    - If you can't find the setting, change nothing, and report it with a photo of the firmware's menus: the node works, but after a power cut it waits for its button.

Report: whether it started from the stick, what the disk line said, whether
it powered off by itself and started to the node's screen with no login prompt, and what that
screen showed (an address, the fingerprint, and a code after
Enter), whether a phone or computer on the same network reached
`http://rikurisetup.local` ("cannot find" or "server not found" means it did
not), which device you installed the certificate on and whether its steps
worked as the page said, whether the browser's fingerprint matched the
claim screen's, and whether claiming, signing out and signing in worked as
steps 12 and 14 say, what **What setup still needs** listed, which name
step 13 suggested, and whether the node opened at its new name; for step 15,
the setting's name and menu as your N150's firmware shows them, what you set
it to, and whether the node started by itself after the unplug. Photos of the screens are enough; never photograph or
send the password. A photo of a code is harmless once the node is claimed, as
that code no longer works.

## 4. One node only

Adding a second node is not offered in this version of Rikuri: a household is one node (the owner's scope direction of 2026-12-17; [household-https-plan.md §11 R9](../architecture/household-https-plan.md#r9-switching-off-the-merged-multi-node-code-as-rework-tasks-not-done-in-this-pr)). Typing `JOIN` on a node's screen says exactly that and changes nothing, the node's page offers no **Add a node**, and `https://rikuri.local` does not lead to your node: open it by its own name (such as `https://rikurisetup.local`) or by the address its screen shows. More than one node comes later, as its own design.

## When it stops

Every stop in the table erases nothing; press Enter to power off.

| The installer says | Meaning, and what to do |
|---|---|
| No internal disk was found to install on. | It found no disk it may use. Report the model of the N150. |
| The installer cannot tell which disk is this USB stick … | It will not risk erasing the stick, or a disk it cannot tell apart from it. Write the stick again, or try another stick. |
| This USB stick is damaged or incomplete. | Write the stick again from the checked file. |
| This machine has no TPM 2.0 the installer can use, or it is switched off. … | The node locks its disk with the machine's TPM. Power off, open the firmware settings (**Delete**, on some machines **F2**, as it starts), set the setting named **TPM**, **PTT**, **fTPM** or **Security Device Support** to **Enabled**, save, and start again from the stick. If there is no such setting, report the machine's model. |
| Secure Boot is off on this machine. … | Power off, open the firmware settings as above, set **CSM** (or **Legacy boot**) to **Disabled** and **Secure Boot** to **Enabled**, with its standard keys; save, and start again from the stick. |
| Nothing was erased. | Something other than a listed number, or other than `ERASE` in capitals (`Erase` stops too), was typed; or Enter alone was pressed when it asked for the recovery passphrase. Start again to install: a new recovery passphrase is shown, and the one written before is no longer needed. |
| That is not the recovery passphrase. … | What was typed differs from the passphrase on the screen. Compare the paper with the screen letter by letter, correct the paper if needed, and type it again. Nothing has been erased. |

**The installer stopped on an unexpected error.** It shows the error under that
line. If it had not yet said **Installing**, nothing was erased; if it had, the
disk may be partly erased, as below. Take a photo
of the whole screen and report it, then follow the last line: press Enter, or
hold the power button until the N150 is off.

One stop can follow an erase: **The install failed. The disk may be partly
erased; nothing else was changed.** Power off, start again from the stick, and
report what the screen showed above that line.

## When the node does not start

Seen on the owner's N150 (2026-12-25): after a fresh install, with the stick
out, the machine did not start the node; the screen kept flashing a page that
asked for **Enter** or **Esc** (probably the firmware's own page; not
confirmed). Setting the firmware's boot order by hand started the node. The
installer now checks that order itself (step 6); this section is for when it
says it could not, or when the firmware changed it again later.

1. Hold the power button until the N150 is off. Take the USB stick out.
2. Press the power button and, as it starts, press **Delete** several times (on some machines **F2**): the firmware's settings open. If the flashing Enter/Esc page appears instead, press **Delete** (or **F2**) while it shows, or power off and try again pressing the key sooner.
3. Find the **Boot** page and its list of options (**Boot Option #1**, **#2** and so on, or **Boot Option Priorities**).
4. Set **Boot Option #1** to the node's disk: the entry named **Fedora**, or, if there is none, the one named after the disk you picked (on the owner's N150 it was listed by its maker, ORICO, or as **NVMe**). Leave the other options as they are. The owner's working setting was option 1 **USB Device**, option 2 the NVMe **Fedora** entry; that also works with the stick out, but with a stick left in, the machine starts the installer instead.
5. Save and exit (often **F10**, then **Yes**). The node starts from its disk; its screen shows **Rikuri Node** within a minute or so.

Some firmware ignores the order an operating system writes, or resets it, for
example after a firmware update, a reset of its settings, or a disk or stick
added or removed. The node does not watch the firmware's settings after it has
started, so if the node stops starting by itself after such a change, set the
order again as above. Changing the boot order does not change the node's disk.
