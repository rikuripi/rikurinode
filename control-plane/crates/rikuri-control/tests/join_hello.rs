//! The new node's `Hello` and the host's admission (household task 3, part
//! 5c, spec §0c items 2 and 3): the hello opens on the host as the new node
//! sent it and is refused when malformed; the host admits a node whose id
//! and key are new to its registry and gives it the lowest free name.
//! Record: docs/build-records/2026-12-11-household-t3-join.md

// The tests sit in a `#[cfg(test)]` module so that clippy.toml's
// `allow-unwrap-in-tests` covers their helpers too, with no `#[allow]`.
#[cfg(test)]
mod tests {
    use base64ct::{Base64, Encoding};
    use rikuri_control::household::Member;
    use rikuri_control::join::{CodeGate, SessionKey};
    use rikuri_control::join_hello::{self, HELLO, HelloError, Joiner, NotAdmitted};
    use rikuri_control::join_link;
    use rikuri_control::join_transfer::{Channel, Role, SealError};
    use ring::rand::SystemRandom;
    use ring::signature::{ECDSA_P384_SHA384_FIXED_SIGNING, EcdsaKeyPair, KeyPair};

    const MADE: u64 = 1_800_000_000;
    const UUID: &str = "1b4e28ba-2fa1-4d3b-a3f5-ef19b5a7633b";
    const OTHER_UUID: &str = "6fa459ea-ee8a-4ca4-894e-db77e160355e";

    async fn keys() -> (SessionKey, SessionKey) {
        let gate = CodeGate::new(MADE).unwrap();
        let code = gate.code();
        let (mut a, mut b) = tokio::io::duplex(8192);
        let host = async move { join_link::host(&mut a, [9; 48], &code, |_| async { true }).await };
        let joiner =
            async move { join_link::joiner(&mut b, [9; 48], &gate, || MADE + 1, |_| {}).await };
        let (h, j) = tokio::join!(host, joiner);
        (h.unwrap(), j.unwrap())
    }

    async fn pair() -> (Channel, Channel) {
        let (h, j) = keys().await;
        (
            Channel::new(&h, Role::Host).unwrap(),
            Channel::new(&j, Role::Joiner).unwrap(),
        )
    }

    fn point() -> Vec<u8> {
        let rng = SystemRandom::new();
        let der = EcdsaKeyPair::generate_pkcs8(&ECDSA_P384_SHA384_FIXED_SIGNING, &rng).unwrap();
        EcdsaKeyPair::from_pkcs8(&ECDSA_P384_SHA384_FIXED_SIGNING, der.as_ref(), &rng)
            .unwrap()
            .public_key()
            .as_ref()
            .to_vec()
    }

    #[tokio::test]
    async fn the_hello_opens_on_the_host_as_the_new_node_sent_it() {
        let (mut host, mut joiner) = pair().await;
        let key = point();
        let sealed = join_hello::seal_hello(&mut joiner, UUID, &key).unwrap();
        let got = join_hello::open_hello(&mut host, &sealed).unwrap();
        assert_eq!(
            got,
            Joiner {
                uuid: UUID.to_owned(),
                key
            }
        );
    }

    #[tokio::test]
    async fn a_hello_that_is_not_one_is_refused_with_words() {
        let key = Base64::encode_string(&point());
        let cases: Vec<(String, &str)> = vec![
            ("not json".to_owned(), "JSON"),
            (format!(r#"{{"uuid":"{UUID}"}}"#), "JSON"),
            (
                format!(r#"{{"uuid":"{UUID}","key":"{key}","name":"x"}}"#),
                "JSON",
            ),
            (format!(r#"{{"uuid":"not-a-uuid","key":"{key}"}}"#), "UUID"),
            (
                // A version-1 UUID.
                format!(r#"{{"uuid":"1b4e28ba-2fa1-11d2-883f-0016d3cca427","key":"{key}"}}"#),
                "UUID",
            ),
            (format!(r#"{{"uuid":"{UUID}","key":"%%%"}}"#), "base64"),
            (
                format!(
                    r#"{{"uuid":"{UUID}","key":"{}"}}"#,
                    Base64::encode_string(&[4u8; 97])
                ),
                "P-384",
            ),
        ];
        for (plain, said) in cases {
            let (mut host, mut joiner) = pair().await;
            let sealed = joiner.seal(HELLO, plain.as_bytes()).unwrap();
            let err = join_hello::open_hello(&mut host, &sealed).unwrap_err();
            let HelloError::Malformed(why) = &err else {
                panic!("{plain}: {err:?}");
            };
            assert!(why.contains(said), "{plain}: {why}");
            assert!(
                err.to_string()
                    .starts_with("the new node's hello is refused: ")
            );
        }
    }

    #[tokio::test]
    async fn a_hello_opens_only_as_a_hello_and_only_once() {
        let (mut host, mut joiner) = pair().await;
        let key = point();
        let other = joiner.seal("household", b"{}").unwrap();
        assert_eq!(
            join_hello::open_hello(&mut host, &other),
            Err(HelloError::Seal(SealError::Opened))
        );
        let sealed = join_hello::seal_hello(&mut joiner, UUID, &key).unwrap();
        // The failed open used nothing up: the next message is not yet due.
        assert_eq!(
            join_hello::open_hello(&mut host, &sealed),
            Err(HelloError::Seal(SealError::Opened))
        );
        // A fresh pair: the hello opens once, then never again.
        let (mut host, mut joiner) = pair().await;
        let sealed = join_hello::seal_hello(&mut joiner, UUID, &key).unwrap();
        assert!(join_hello::open_hello(&mut host, &sealed).is_ok());
        assert_eq!(
            join_hello::open_hello(&mut host, &sealed),
            Err(HelloError::Seal(SealError::Opened))
        );
    }

    fn member(uuid: &str, name: &str, key: &[u8], joined: u32, removed: bool) -> Member {
        Member {
            uuid: uuid.to_owned(),
            name: name.to_owned(),
            key: Base64::encode_string(key),
            joined,
            removed,
            pending: false,
        }
    }

    fn uuid(n: u32) -> String {
        format!("{n:08x}-0000-4000-8000-000000000000")
    }

    #[test]
    fn the_lowest_name_no_member_has_is_given() {
        let joiner = Joiner {
            uuid: UUID.to_owned(),
            key: point(),
        };
        assert_eq!(
            join_hello::admit(&[], &joiner).unwrap().as_str(),
            "rikuri01"
        );
        let members = [
            member(&uuid(1), "rikuri01", &point(), 1, false),
            member(&uuid(2), "rikuri03", &point(), 2, false),
        ];
        assert_eq!(
            join_hello::admit(&members, &joiner).unwrap().as_str(),
            "rikuri02"
        );
        // A removed member keeps its name until task 6 takes its entry out;
        // a name that is not rikuriNN takes none of them.
        let members = [
            member(&uuid(1), "rikuri01", &point(), 1, false),
            member(&uuid(2), "rikuri02", &point(), 2, true),
            member(&uuid(3), "kitchen", &point(), 3, false),
        ];
        assert_eq!(
            join_hello::admit(&members, &joiner).unwrap().as_str(),
            "rikuri03"
        );
        // A name read in another case is the same name.
        let members = [member(&uuid(1), "RIKURI01", &point(), 1, false)];
        assert_eq!(
            join_hello::admit(&members, &joiner).unwrap().as_str(),
            "rikuri02"
        );
    }

    #[test]
    fn a_node_or_key_already_listed_is_not_admitted() {
        let key = point();
        let joiner = Joiner {
            uuid: UUID.to_owned(),
            key: key.clone(),
        };
        for removed in [false, true] {
            let same_id = [member(UUID, "rikuri04", &point(), 4, removed)];
            assert_eq!(
                join_hello::admit(&same_id, &joiner),
                Err(NotAdmitted::AlreadyMember("rikuri04".to_owned())),
                "removed {removed}"
            );
            let same_key = [member(OTHER_UUID, "rikuri05", &key, 5, removed)];
            assert_eq!(
                join_hello::admit(&same_key, &joiner),
                Err(NotAdmitted::KeyInUse("rikuri05".to_owned())),
                "removed {removed}"
            );
        }
        assert_eq!(
            NotAdmitted::AlreadyMember("rikuri04".to_owned()).to_string(),
            "this node is already in your household, as rikuri04"
        );
        assert_eq!(
            NotAdmitted::KeyInUse("rikuri05".to_owned()).to_string(),
            "this node's key is already rikuri05's in your household"
        );
    }

    // `admit` compares listed keys as strings; that is the same as comparing
    // keys only because standard base64 as base64ct reads it has one
    // spelling per key. Pin that: the unused bits set is refused.
    #[test]
    fn a_key_has_one_base64_spelling() {
        let key = point();
        let text = Base64::encode_string(&key);
        assert!(
            text.ends_with("=="),
            "97 bytes end in one byte and two pads"
        );
        let mut other = text.clone().into_bytes();
        let at = other.len() - 3;
        // The last character before the pads carries 4 unused bits.
        let alphabet = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let index = alphabet.iter().position(|c| *c == other[at]).unwrap();
        other[at] = alphabet[index ^ 1];
        let other = String::from_utf8(other).unwrap();
        assert_ne!(other, text);
        assert!(Base64::decode_vec(&other).is_err(), "{other}");
        assert_eq!(Base64::decode_vec(&text).unwrap(), key);
    }

    #[test]
    fn with_every_name_taken_none_is_given() {
        let joiner = Joiner {
            uuid: UUID.to_owned(),
            key: point(),
        };
        let key = point();
        let members: Vec<Member> = (1..=99)
            .map(|n| member(&uuid(n), &format!("rikuri{n:02}"), &key, n, false))
            .collect();
        assert_eq!(
            join_hello::admit(&members, &joiner),
            Err(NotAdmitted::NoName)
        );
        assert_eq!(
            NotAdmitted::NoName.to_string(),
            "your household has no free name left (rikuri01 to rikuri99)"
        );
        // One free in the middle.
        let mut members = members;
        members.remove(41);
        assert_eq!(
            join_hello::admit(&members, &joiner).unwrap().as_str(),
            "rikuri42"
        );
    }
}
