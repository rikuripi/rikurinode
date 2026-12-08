# Build Record — D28 clarified: an existing CA stays P-256; the image-signing keys' move planned

| | |
|---|---|
| **Date** | 2026-12-08 |
| **Author / session** | Claude (Opus 5.5, Hermes desktop session on the VPS) for Henry Chen |
| **Branch** | `plan/d28-keys-clarified`, from `main` at `5ede587`; worktree `/home/hermes/wt/rikurinode-d28-keys` |
| **Commits** | (filled at close-out) |
| **Status** | IN PROGRESS |
| **Change type** | plan clarification (owner decisions) |

## Intent: the owner's words

- Asked how a node set up before D28 part 2 (#206) switches its P-256 CA
  (offer, force, or never): "The old node stays P-256." (2026-12-08).
- Asked whether to prepare replacing the OS image-signing keys, both P-256:
  "Ok prepare next steps." (2026-12-08).

## Task Contract

1. **Outcome:** D28's row in the platform plan records both clarifications,
   and this record holds the prepared steps for the signing keys.
2. **Scope:** high-risk (the update path's trust; BUILD-PROCEDURE, "Risk
   tiers"). Documentation only: `docs/architecture/platform-plan.md` D28's
   row; this record. **Not included:** any workflow, image or key change;
   the threat model's T27 (#206 rewrites it; edited after #206 merges, if
   still needed); the experiment itself (not yet authorized).
3. **Done when:** link and citation checks; the row's column count holds;
   `git diff --check`; CI's full gate; one verifier pass.
4. **Authority:** these two files; commit, push, a draft PR. The owner merges.
5. **Limits:** one task; two repair cycles; two review rounds.

## Plan

- [x] I will know this works when D28's row states both clarifications in
  the owner's words, the steps survive review as safe for the update path
  and for the keys, every link resolves, and CI's full gate passes.

## Facts read (2026-12-08)

- Both shipped public keys are ECDSA P-256 (`openssl pkey -pubin -text`:
  "Public-Key: (256 bit)" for `image/rootfs/usr/share/rikuri/signing/rikuri-main.pub`
  and `rikuri-spare.pub`); `image/check_image_root.py` pins their SHA-256.
- The node verifies with containers/image: `signature/internal/sigstore_payload.go`
  sets `sigstoreHarcodedHashAlgorithm = crypto.SHA256` and calls
  `sigstoreSignature.LoadVerifier(key, sigstoreHarcodedHashAlgorithm)`
  (containers/image `main` and containers/container-libs `main`, read
  2026-12-08).
- cosign loads a signing key with `signature.LoadDefaultSignerVerifier`
  (`pkg/cosign/keys.go`, `LoadPrivateKey`), whose default for a P-384 key is
  SHA-384; cosign's own algorithm list pairs P-384 only with SHA-384
  (`PKIX_ECDSA_P384_SHA_384`).
- So the likely result is that a node refuses an image signed with a P-384
  key. This is inferred from source, not run: the CI proof below settles it.
- The proof already exists for P-256: `image/drill/signature_policy.py`, run
  by `image.yml` on image changes, makes throwaway keys with
  `cosign generate-key-pair` and has the image's own skopeo and policy
  accept or refuse each case.

## Prepared steps (none started)

1. **Experiment (agent, CI only, throwaway keys; needs the owner's go, since
   it edits a workflow-run script).** One question: does the image's own
   skopeo, under its own policy, accept a cosign signature made with a P-384
   key? Make the throwaway keys with `openssl` (P-384) and `cosign
   import-key-pair`, sign as `signature_policy.py` does, read with the
   image's skopeo. Keep, simplify or drop:
   - **Accepted:** go to step 2.
   - **Refused (expected):** P-384 signing waits for containers/image to
     verify with the key's hash. The agent opens an upstream issue asking
     containers/image to verify with the key's own hash (or follows one if
     it exists), the weekly watch tracks it, and the keys stay P-256 meanwhile.
     Alternatives with their costs go to the owner then: Ed25519 keys (if
     the library verifies them: a curve D28 did not choose, and also
     256-bit) or keeping P-256 until upstream moves.
2. **The owner makes two P-384 keys, offline** (only if step 1 accepts).
   No unencrypted private key ever touches a disk: deleting or `shred`ding a
   file does not reliably erase it on SSDs, copy-on-write or journaled
   filesystems.
   - Boot the owner's computer from a live Linux USB stick with the network
     off and no internal disk mounted; cosign, pinned and its checksum
     verified, comes on a second stick.
   - Turn swap off first: run `swapoff -a`, and check that `swapon --show`
     prints nothing. `/dev/shm` is tmpfs, which can be swapped to an internal
     disk's swap area even when that disk's filesystems are not mounted.
   - Work only in RAM (`cd /dev/shm`): make the key there with `openssl`
     (P-384), import it with `cosign import-key-pair --key <file>
     --output-key-prefix rikuri-main-2`, which writes it encrypted under a
     password the owner chooses; the same for `rikuri-spare-2`.
   - Copy only the encrypted `.key` files and the `.pub` files to the
     storage stick; power the computer off, which clears the RAM.
   - The spare's encrypted key and its written password are kept in two
     places, apart. The agent receives only the two `.pub` files and their
     SHA-256. The exact commands are the ones step 1's experiment ran with
     throwaway keys, so they are proven before the owner runs them.
3. **Release N, the bridge (agent):** the image ships four public keys
   (the two P-256 and the two P-384) in `policy.json`'s `keyPaths`;
   `check_image_root.py` pins all four; the signature proof covers each.
   Release N is signed with the old main key, so every node already in the
   field accepts it; its fixed tag and signature stay published for as long
   as any old key is still trusted anywhere.
4. **Release N+1:** the owner sets the new main key in the Environment
   (`gh secret set COSIGN_PRIVATE_KEY --env image-publish < rikuri-main-2.key`,
   and its password as `COSIGN_PASSWORD`); N+1 is signed with it. A node on
   N or later accepts it.
5. **A node older than N must pass through N.** A node on a release before
   N trusts only the P-256 keys and would refuse N+1 or anything later. So
   before N+1 ships, the updater (stage 6) must move such a node to N first,
   then onward; §4.2 already says an update moves the node to the next
   release, and this makes N a release that is never skipped. Until that
   updater exists and is drilled with a node two releases behind, steps 4
   and 6 wait. Today only the owner's N150 and CI's VMs run the image.
6. **Removing the old keys (agent, then owner):** only in a later release,
   once the updater enforces the bridge (step 5); the old spare's private
   half is destroyed by the owner after that.

Each of steps 3 to 6 is a high-risk change with its own record, the VM
drill and the verifier.

## Evidence log

- `platform-plan.md` D28's row: two dated clarifications appended; the
  decision's text before them unchanged.

### Verifier round 1 at `ded3944` (GPT-5.6): FAIL

- Report: `~/reviews/rikurinode/pr207-ded394405-r1.md`; CI full gate passed.
- I1: removing the old keys two releases later could strand a node that
  skipped the overlap releases.
- I2: the key steps wrote an unencrypted key to disk and relied on `shred`.
- I3: D28's row linked `2026-12-08-ca-p384.md`, which exists only in #206.
- Nits: the record not closed out and without its acceptance line; an
  unclear sentence about the upstream issue.

### Repair 1

- I1: release N is a bridge every older node passes through, enforced by
  the stage 6 updater before N+1 ships; old keys leave only after that
  (steps 3 to 6); the "protects every later node" claim removed; D28's row
  says "bridge release".
- I2: keys are made in RAM on an offline live system, only encrypted keys
  reach a stick, the computer is powered off (step 2).
- I3: D28's row names pull request #206 and the record's file name instead
  of a path that does not exist yet.
- Nits: acceptance line added; the upstream sentence rewritten.

### Verifier round 2 at `d41fe92` (GPT-5.6): FAIL, owner decision on Telegram

- Report: `~/reviews/rikurinode/pr207-d41fe9217-r2.md`.
- R2-I1: `/dev/shm` is tmpfs and can be swapped to a disk, so the plaintext key could still reach a disk. The round cap sent it to the owner, who chose option 1 (add the fix, accept on CI, 2026-12-08). #207 was merged before the fix was pushed, so it goes in this follow-up PR.
- Fix: step 2 now says to run `swapoff -a` and check that `swapon --show` prints nothing before the key is made. Docs only; no other change.

## Outcome
