//! The transfer's sealed channel (household task 3, part 5c): both sides of
//! an honest join talk both ways; a message opens only once, in order, in
//! the direction it was sent, as its kind, and under its own join.
//! Record: docs/build-records/2026-12-11-household-t3-join.md

// The tests sit in a `#[cfg(test)]` module so that clippy.toml's
// `allow-unwrap-in-tests` covers their helpers too, with no `#[allow]`.
#[cfg(test)]
mod tests {
    use rikuri_control::join::{CodeGate, SessionKey};
    use rikuri_control::join_link;
    use rikuri_control::join_transfer::{Channel, MAX_SEALED, Role, SealError};

    const MADE: u64 = 1_800_000_000;

    /// The host's and the new node's session keys from one honest join over
    /// an in-memory pipe.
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

    #[tokio::test]
    async fn both_sides_talk_both_ways_in_order() {
        let (mut host, mut joiner) = pair().await;
        let hello = joiner.seal("hello", b"node id and key").unwrap();
        assert_eq!(host.open("hello", &hello).unwrap(), b"node id and key");
        for n in 0..3u8 {
            let msg = host.seal("household", &[n; 40]).unwrap();
            assert_eq!(joiner.open("household", &msg).unwrap(), vec![n; 40]);
        }
        let done = joiner.seal("installed", b"").unwrap();
        assert_eq!(host.open("installed", &done).unwrap(), b"");
    }

    #[tokio::test]
    async fn a_sealed_message_hides_what_it_carries() {
        let (mut host, _) = pair().await;
        let plain = b"the household CA key, which must never cross in the clear";
        let sealed = host.seal("household", plain).unwrap();
        assert_eq!(sealed.len(), plain.len() + 16, "the text and its tag");
        assert!(
            !sealed
                .windows(16)
                .any(|w| plain.windows(16).any(|p| p == w)),
            "no part of the text shows"
        );
    }

    #[tokio::test]
    async fn a_changed_or_cut_message_does_not_open() {
        let (mut host, mut joiner) = pair().await;
        let sealed = host.seal("household", b"payload").unwrap();
        for i in [0, 3, sealed.len() - 1] {
            let mut changed = sealed.clone();
            changed[i] ^= 1;
            assert_eq!(
                joiner.open("household", &changed),
                Err(SealError::Opened),
                "byte {i}"
            );
        }
        assert_eq!(
            joiner.open("household", &sealed[..sealed.len() - 1]),
            Err(SealError::Opened)
        );
        assert_eq!(joiner.open("household", &[]), Err(SealError::Opened));
        // A failed try does not use up the message's place.
        assert_eq!(joiner.open("household", &sealed).unwrap(), b"payload");
    }

    #[tokio::test]
    async fn a_message_opens_once_and_in_order() {
        let (mut host, mut joiner) = pair().await;
        let first = host.seal("household", b"one").unwrap();
        let second = host.seal("household", b"two").unwrap();
        assert_eq!(
            joiner.open("household", &second),
            Err(SealError::Opened),
            "out of order"
        );
        assert_eq!(joiner.open("household", &first).unwrap(), b"one");
        assert_eq!(
            joiner.open("household", &first),
            Err(SealError::Opened),
            "replayed"
        );
        assert_eq!(joiner.open("household", &second).unwrap(), b"two");
    }

    #[tokio::test]
    async fn a_message_opens_only_as_its_kind() {
        let (mut host, mut joiner) = pair().await;
        let sealed = host.seal("household", b"payload").unwrap();
        assert_eq!(joiner.open("installed", &sealed), Err(SealError::Opened));
        assert_eq!(joiner.open("household", &sealed).unwrap(), b"payload");
    }

    #[tokio::test]
    async fn a_message_sent_back_to_its_sender_does_not_open() {
        let (h, _) = keys().await;
        let mut host = Channel::new(&h, Role::Host).unwrap();
        let mut also_host = Channel::new(&h, Role::Host).unwrap();
        let sealed = host.seal("household", b"payload").unwrap();
        assert_eq!(also_host.open("household", &sealed), Err(SealError::Opened));
    }

    #[tokio::test]
    async fn a_message_from_another_join_does_not_open() {
        let (mut host, _) = pair().await;
        let (_, mut other_joiner) = pair().await;
        let sealed = host.seal("household", b"payload").unwrap();
        assert_eq!(
            other_joiner.open("household", &sealed),
            Err(SealError::Opened)
        );
    }

    #[tokio::test]
    async fn the_size_is_capped_both_ways() {
        let (mut host, mut joiner) = pair().await;
        let largest = vec![7u8; MAX_SEALED - 16];
        let sealed = host.seal("household", &largest).unwrap();
        assert_eq!(sealed.len(), MAX_SEALED);
        assert_eq!(joiner.open("household", &sealed).unwrap(), largest);
        assert_eq!(
            host.seal("household", &vec![7u8; MAX_SEALED - 15]),
            Err(SealError::TooLarge)
        );
        assert_eq!(
            joiner.open("household", &vec![7u8; MAX_SEALED + 1]),
            Err(SealError::TooLarge)
        );
    }

    #[test]
    fn each_error_says_what_went_wrong() {
        assert!(SealError::TooLarge.to_string().contains("65536"));
        assert!(SealError::Opened.to_string().contains("did not open"));
        assert!(SealError::Exhausted.to_string().contains("sent all"));
    }
}
