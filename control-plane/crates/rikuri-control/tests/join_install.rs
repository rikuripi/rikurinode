//! The new node's install of a household (household task 3, part 5c, spec
//! §0c item 5's writes): the household's files written in order under a
//! mark, the node's next start loading the household CA; an install cut
//! after any write leaves the mark, and the next start forgets the folder
//! and starts over as a new node.
//! Record: docs/build-records/2026-12-11-household-t3-join.md

mod common;

// The tests sit in a `#[cfg(test)]` module so that clippy.toml's
// `allow-unwrap-in-tests` covers their helpers too, with no `#[allow]`.
#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use rikuri_control::hostname::NodeName;
    use rikuri_control::household;
    use rikuri_control::join_hello::Joiner;
    use rikuri_control::join_household::{self, Household, JOINING, TransferError};
    use rikuri_control::owner::{self, OwnerFile};
    use rikuri_control::state::StateDir;
    use rikuri_control::{claim, node_id, node_key, password, tls};

    use crate::common::{Scratch, boot_only};

    const MADE: u64 = 1_800_000_000;

    /// A host and a new node, both booted as real nodes are; the household
    /// is the host's own CA, its owner's hash and its registry with the new
    /// node added.
    struct Two {
        _host: Scratch,
        scratch: Scratch,
        dir: StateDir,
        uuid: String,
        key: Vec<u8>,
        old_ca: Vec<u8>,
        household: Household,
    }

    fn two() -> Two {
        let (h, j) = (Scratch::new(), Scratch::new());
        let host_boot = boot_only(&h);
        let host = StateDir::open(&h.0).unwrap();
        let host_uuid = node_id::ensure(&host, MADE).unwrap();
        let host_key = host_boot.node_key.public().to_vec();
        drop(host_boot);
        let joiner_boot = boot_only(&j);
        let dir = StateDir::open(&j.0).unwrap();
        let uuid = node_id::ensure(&dir, MADE).unwrap();
        let key = joiner_boot.node_key.public().to_vec();
        let old_ca = joiner_boot.identity.ca_der.clone();
        drop(joiner_boot);
        let joiner = Joiner {
            uuid: uuid.clone(),
            key: key.clone(),
        };
        let name = NodeName::parse("kitchen").unwrap();
        let admitted =
            household::add_pending(&host, &host_uuid, &host_key, &name, &joiner).unwrap();
        let household = Household {
            ca_cert: host.read(tls::CA_CERT).unwrap().unwrap(),
            ca_key: host.read(tls::CA_KEY).unwrap().unwrap(),
            owner: OwnerFile {
                password_hash: password::hash("correct horse battery").unwrap(),
                set_unix: MADE,
            },
            registry: admitted.for_joiner,
            name: admitted.name,
        };
        Two {
            _host: h,
            scratch: j,
            dir,
            uuid,
            key,
            old_ca,
            household,
        }
    }

    fn names(dir: &StateDir) -> BTreeSet<String> {
        std::fs::read_dir(dir.root())
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect()
    }

    #[test]
    fn an_honest_install_writes_the_household_and_the_next_start_serves_its_ca() {
        let t = two();
        assert!(t.dir.exists(claim::FILE), "the new node armed a claim");
        let node_key_before = t.dir.read(node_key::FILE).unwrap();
        let uuid_before = t.dir.read(node_id::FILE).unwrap();
        let registry = join_household::install(&t.dir, &t.uuid, &t.key, &t.household).unwrap();
        assert_eq!(registry.me(), t.uuid);
        assert_eq!(
            t.dir.read(tls::CA_CERT).unwrap().unwrap(),
            t.household.ca_cert
        );
        assert_eq!(
            t.dir.read(tls::CA_KEY).unwrap().unwrap(),
            t.household.ca_key
        );
        for gone in [
            tls::SERVER_CERT,
            tls::SERVER_KEY,
            tls::SERVER_META,
            claim::FILE,
            JOINING,
        ] {
            assert!(!t.dir.exists(gone), "{gone} is still there");
        }
        let owner = owner::load(&t.dir).unwrap().unwrap();
        assert_eq!(owner.password_hash, t.household.owner.password_hash);
        assert_eq!(owner.set_unix, MADE);
        assert!(owner::verify_password(&t.dir, "correct horse battery").unwrap());
        assert!(household::load(&t.dir, &t.uuid, &t.key).unwrap().is_some());
        // The node's own id and key are kept: the registry pins them.
        assert_eq!(t.dir.read(node_key::FILE).unwrap(), node_key_before);
        assert_eq!(t.dir.read(node_id::FILE).unwrap(), uuid_before);
        // The next start serves the household CA, with a new server
        // certificate, and makes no CA of its own.
        let booted = boot_only(&t.scratch);
        assert!(!booted.identity.ca_created);
        assert_eq!(booted.identity.ca_der, t.household.ca_cert);
        assert_ne!(booted.identity.ca_der, t.old_ca);
        assert!(booted.armed.is_none(), "a joined node arms no claim code");
    }

    #[test]
    fn an_install_that_fails_its_checks_writes_nothing() {
        let t = two();
        owner::set_password(&t.dir, "another long password", MADE).unwrap();
        let before = names(&t.dir);
        let ca_before = t.dir.read(tls::CA_CERT).unwrap();
        match join_household::install(&t.dir, &t.uuid, &t.key, &t.household) {
            Err(TransferError::Refused(why)) => {
                assert!(why.contains("already has an owner"), "{why}")
            }
            other => panic!("{other:?}"),
        }
        // The only new name is the empty lock file the install now takes
        // with the claim (verifier I1): a lock, never state.
        let mut after = names(&t.dir);
        assert!(after.remove(owner::LOCK), "{after:?}");
        assert_eq!(after, before);
        assert_eq!(t.dir.read(tls::CA_CERT).unwrap(), ca_before);
    }

    // Verifier I1 (PR #220, round 1): the claim and a household's install
    // both make the first owner. Each takes owner::LOCK and looks again under
    // it, so whichever writes second sees the other's owner and writes
    // nothing. The test holds the lock where the other path would.
    const WAIT: std::time::Duration = std::time::Duration::from_millis(400);

    #[test]
    fn an_install_waits_for_a_claim_under_way_and_then_takes_nothing() {
        let t = two();
        let ca_before = t.dir.read(tls::CA_CERT).unwrap();
        let held = t.dir.lock(owner::LOCK).unwrap();
        let (dir, uuid, key, household) = (
            t.dir.clone(),
            t.uuid.clone(),
            t.key.clone(),
            t.household.clone(),
        );
        let install =
            std::thread::spawn(move || join_household::install(&dir, &uuid, &key, &household));
        std::thread::sleep(WAIT);
        assert!(
            !install.is_finished(),
            "the install did not wait for the claim's lock"
        );
        // The claim writes its owner while it holds the lock.
        owner::set_password(&t.dir, "the claimant's password", MADE).unwrap();
        drop(held);
        match install.join().unwrap() {
            Err(TransferError::Refused(why)) => {
                assert!(why.contains("already has an owner"), "{why}")
            }
            other => panic!("{other:?}"),
        }
        assert!(owner::verify_password(&t.dir, "the claimant's password").unwrap());
        assert_eq!(t.dir.read(tls::CA_CERT).unwrap(), ca_before);
        assert!(!t.dir.exists(household::FILE));
        assert!(!t.dir.exists(JOINING));
    }

    #[test]
    fn a_claim_that_finds_the_household_installed_sets_no_owner() {
        let t = two();
        let held = t.dir.lock(owner::LOCK).unwrap();
        let dir = t.dir.clone();
        // Hashed here, not in the thread: the thread only writes, so a
        // finished thread means it did not wait for the lock.
        let claimant = OwnerFile {
            password_hash: password::hash("the claimant's password").unwrap(),
            set_unix: MADE + 1,
        };
        let claim = std::thread::spawn(move || owner::write_first(&dir, &claimant));
        std::thread::sleep(WAIT);
        assert!(
            !claim.is_finished(),
            "the claim's owner write did not wait for the install's lock"
        );
        // The install writes the household's owner while it holds the lock.
        t.dir.write_json(owner::FILE, &t.household.owner).unwrap();
        drop(held);
        assert_eq!(claim.join().unwrap().unwrap(), owner::First::AlreadyOwned);
        let owner = owner::load(&t.dir).unwrap().unwrap();
        assert_eq!(owner.password_hash, t.household.owner.password_hash);
        assert_eq!(owner.set_unix, MADE);
        assert!(!owner::verify_password(&t.dir, "the claimant's password").unwrap());
    }

    #[test]
    fn a_first_owner_is_set_once() {
        let t = two();
        assert_eq!(
            owner::set_first(&t.dir, "the first password here", MADE).unwrap(),
            owner::First::Set
        );
        assert!(owner::verify_password(&t.dir, "the first password here").unwrap());
        assert_eq!(
            owner::set_first(&t.dir, "a second password here", MADE + 1).unwrap(),
            owner::First::AlreadyOwned
        );
        assert!(owner::verify_password(&t.dir, "the first password here").unwrap());
        assert_eq!(owner::load(&t.dir).unwrap().unwrap().set_unix, MADE);
        // The policy still applies before anything else.
        let fresh = two();
        assert!(owner::set_first(&fresh.dir, "short", MADE).is_err());
        assert!(!owner::exists(&fresh.dir));
    }

    /// Where an install is cut: the file whose write or removal fails.
    #[derive(Clone, Copy, Debug)]
    enum Cut {
        Write(&'static str),
        Remove(&'static str),
    }

    const CUTS: [Cut; 9] = [
        Cut::Remove(tls::SERVER_META),
        Cut::Remove(tls::SERVER_CERT),
        Cut::Remove(tls::SERVER_KEY),
        Cut::Write(tls::CA_KEY),
        Cut::Write(tls::CA_CERT),
        Cut::Write(owner::FILE),
        Cut::Remove(claim::FILE),
        Cut::Write(household::FILE),
        Cut::Write(JOINING),
    ];

    #[test]
    fn an_install_cut_after_any_write_is_forgotten_by_the_next_start() {
        for cut in CUTS {
            let t = two();
            // A folder where the file (or its temporary file) goes makes
            // that one step fail, as a power cut there would stop it.
            let blocker = match cut {
                Cut::Write(name) => t.dir.path(&format!("{name}.tmp")),
                Cut::Remove(name) => {
                    t.dir.remove(name).unwrap();
                    t.dir.path(name)
                }
            };
            std::fs::create_dir(&blocker).unwrap();
            std::fs::write(blocker.join("x"), b"x").unwrap();
            let err = join_household::install(&t.dir, &t.uuid, &t.key, &t.household).unwrap_err();
            assert!(matches!(err, TransferError::Install(_)), "{cut:?}: {err:?}");
            assert!(
                err.to_string().contains("could not install the household"),
                "{cut:?}: {err}"
            );
            std::fs::remove_dir_all(&blocker).unwrap();
            if matches!(cut, Cut::Write(JOINING)) {
                // Cut before the mark: nothing was written.
                assert!(!t.dir.exists(JOINING));
                assert_eq!(t.dir.read(tls::CA_CERT).unwrap().unwrap(), t.old_ca);
                assert!(!join_household::finish_join(&t.dir).unwrap());
                continue;
            }
            assert!(t.dir.exists(JOINING), "{cut:?}: no mark");
            // The next start forgets the folder: a new node, with a new CA
            // of its own and a claim code, holding no household secret.
            let booted = boot_only(&t.scratch);
            assert!(booted.identity.ca_created, "{cut:?}");
            assert_ne!(booted.identity.ca_der, t.household.ca_cert, "{cut:?}");
            assert!(booted.armed.is_some(), "{cut:?}: no claim code");
            for gone in [owner::FILE, household::FILE, JOINING] {
                assert!(!t.dir.exists(gone), "{cut:?}: {gone} is still there");
            }
            assert!(!join_household::finish_join(&t.dir).unwrap());
        }
    }

    #[test]
    fn finish_join_forgets_every_file_but_the_locks_and_the_mark_last() {
        let t = two();
        assert!(!join_household::finish_join(&t.dir).unwrap());
        assert!(t.dir.exists(tls::CA_CERT), "nothing to finish: kept");
        t.dir.write(JOINING, b"").unwrap();
        let _ = t.dir.lock("held.lock").unwrap();
        assert!(join_household::finish_join(&t.dir).unwrap());
        let left: Vec<String> = names(&t.dir).into_iter().collect();
        assert!(left.iter().all(|n| n.ends_with(".lock")), "left: {left:?}");
        assert!(!join_household::finish_join(&t.dir).unwrap());
    }

    // Hand mutant 92n survived: the mark must be removed last, so a folder
    // that cannot be forgotten whole keeps it and the next start tries again.
    #[test]
    fn a_forget_that_stops_part_way_keeps_the_mark() {
        let t = two();
        t.dir.write(JOINING, b"").unwrap();
        // Named after the mark, so it is reached after the mark would be.
        let blocker = t.dir.path("zz-not-a-file");
        std::fs::create_dir(&blocker).unwrap();
        std::fs::write(blocker.join("x"), b"x").unwrap();
        assert!(join_household::finish_join(&t.dir).is_err());
        assert!(t.dir.exists(JOINING), "the mark went before the folder");
        std::fs::remove_dir_all(&blocker).unwrap();
        assert!(join_household::finish_join(&t.dir).unwrap());
        assert!(!t.dir.exists(JOINING));
    }
}
