// Property tests of the smoke run's answer reader (THREAT_MODEL.md §6, added
// after red-team H6 on PR #226, issue #231: `smoke::parse_answer` and its
// `dechunk`): any bytes, and chunked bodies with any size line up to
// `u64::MAX`, are read or refused without a panic; a body sent in chunks
// reads back as sent.
// Record: docs/build-records/2026-12-19-smoke-dechunk-overflow.md

use proptest::prelude::*;

use super::*;
use crate::prop::{CASES, config, timed};

const CHUNKED_HEAD: &[u8] = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n";

// The pieces of a chunked body: size lines in hex (small, huge, and the
// largest values), extensions, line ends, and arbitrary bytes between them.
fn chunkish() -> impl Strategy<Value = Vec<u8>> {
    prop::collection::vec(
        prop_oneof![
            any::<u64>().prop_map(|n| format!("{n:x}").into_bytes()),
            (u64::MAX - 4..=u64::MAX).prop_map(|n| format!("{n:x}").into_bytes()),
            (0u64..16).prop_map(|n| format!("{n:x}").into_bytes()),
            Just(b"\r\n".to_vec()),
            Just(b";x=y".to_vec()),
            Just(b"0\r\n\r\n".to_vec()),
            prop::collection::vec(any::<u8>(), 0..8),
        ],
        0..16,
    )
    .prop_map(|parts| parts.concat())
}

proptest! {
    #![proptest_config(config(CASES))]

    #[test]
    fn any_bytes_are_read_or_refused_without_a_panic(
        bytes in prop::collection::vec(any::<u8>(), 0..400)
    ) {
        let (_, quick) = timed(|| parse_answer(&bytes));
        prop_assert!(quick);
    }

    #[test]
    fn any_chunked_body_is_read_or_refused_without_a_panic(rest in chunkish()) {
        let raw = [CHUNKED_HEAD, &rest].concat();
        let (out, quick) = timed(|| parse_answer(&raw));
        prop_assert!(quick);
        if let Ok(answer) = out {
            // What is read never outgrows what was sent.
            prop_assert!(answer.body.len() <= rest.len());
        }
    }

    #[test]
    fn a_body_sent_in_chunks_reads_back(
        chunks in prop::collection::vec(prop::collection::vec(any::<u8>(), 1..40), 0..8)
    ) {
        let mut raw = CHUNKED_HEAD.to_vec();
        for chunk in &chunks {
            raw.extend_from_slice(format!("{:x}\r\n", chunk.len()).as_bytes());
            raw.extend_from_slice(chunk);
            raw.extend_from_slice(b"\r\n");
        }
        raw.extend_from_slice(b"0\r\n\r\n");
        let answer = parse_answer(&raw).map_err(TestCaseError::fail)?;
        prop_assert_eq!(answer.body, chunks.concat());
    }
}
