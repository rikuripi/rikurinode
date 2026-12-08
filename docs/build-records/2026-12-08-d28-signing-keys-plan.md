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
     verify with the key's hash. The project files or follows that upstream
     issue, the weekly watch tracks it, and the keys stay P-256 meanwhile.
     Alternatives with their costs go to the owner then: Ed25519 keys (if
     the library verifies them: a curve D28 did not choose, and also
     256-bit) or keeping P-256 until upstream moves.
2. **The owner makes two P-384 keys, offline** (only if step 1 accepts):
   on the owner's own computer, never on the node or this server, with
   cosign pinned and its checksum verified:
   `openssl ecparam -name secp384r1 -genkey -noout | openssl pkcs8 -topk8 -nocrypt -out k.pem`,
   then `cosign import-key-pair --key k.pem --output-key-prefix rikuri-main-2`
   (it asks for a password), the same for `rikuri-spare-2`, then `shred k.pem`.
   The spare's private half stays offline (a USB stick and a written
   password, in two places). The owner sets the new main key in the
   Environment: `gh secret set COSIGN_PRIVATE_KEY --env image-publish < rikuri-main-2.key`
   and its password as `COSIGN_PASSWORD`, **only at step 4**. The agent
   receives only the two `.pub` files and their SHA-256.
3. **Release N (agent):** the image ships four public keys (the two P-256
   and the two P-384) in `policy.json`'s `keyPaths`; `check_image_root.py`
   pins all four; the signature proof covers each; release N is still
   signed with the old main key, so every node already in the field accepts
   it.
4. **Release N+1:** the owner swaps the Environment's secret to the new main
   key; N+1 is signed with it; a node on N accepts it.
5. **Release N+2 (agent):** the old public keys leave the image and the
   check; the old spare's private half is destroyed by the owner.

Each of steps 3 to 5 is a high-risk change with its own record, the VM
drill and the verifier. Today only the owner's N150 and CI's VMs run the
image, so the overlap costs two releases and protects every later node.

## Evidence log

- `platform-plan.md` D28's row: two dated clarifications appended; the
  decision's text before them unchanged.

## Outcome

(filled at close-out)
