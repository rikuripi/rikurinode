//! The smoke run's answer reader refuses a chunk size near `usize::MAX` with a
//! typed error instead of panicking (issue #231, red-team H6 on PR #226; the
//! report's red test, kept as written).
//! Record: docs/build-records/2026-12-19-smoke-dechunk-overflow.md

#[cfg(test)]
mod tests {
    use rikuri_control::smoke;

    #[test]
    fn a_huge_chunk_size_is_refused_not_a_panic() {
        for size in ["ffffffffffffffff", "fffffffffffffffe"] {
            let raw =
                format!("HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n{size}\r\n0\r\n\r\n");
            let got = std::panic::catch_unwind(|| smoke::parse_answer(raw.as_bytes()));
            assert!(
                matches!(got, Ok(Err(_))),
                "size {size}: expected a typed refusal, got {got:?}"
            );
        }
    }

    fn refusal(size: &str) -> String {
        let raw = format!(
            "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n{size}\r\nhi\r\n0\r\n\r\n"
        );
        match std::panic::catch_unwind(|| smoke::parse_answer(raw.as_bytes())) {
            Ok(Err(why)) => why,
            other => panic!("size {size}: expected a typed refusal, got {other:?}"),
        }
    }

    /// A size whose data and line end cannot be counted (size + 2 past
    /// `usize::MAX`) is a bad size line, as every other unreadable size is;
    /// the largest size that can still be counted is a short body. The two
    /// cases pin the boundary of the overflow check.
    #[test]
    fn a_size_past_counting_is_a_bad_chunk_size_and_the_last_countable_is_short() {
        assert_eq!(refusal("ffffffffffffffff"), "a bad chunk size");
        assert_eq!(refusal("fffffffffffffffe"), "a bad chunk size");
        assert_eq!(refusal("fffffffffffffffd"), "the body ended inside a chunk");
        assert_eq!(refusal("ffffffff"), "the body ended inside a chunk");
    }
}
