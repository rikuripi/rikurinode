// Property tests of the JSON bodies the API accepts (THREAT_MODEL.md §6, first
// targets: `ClaimRequest`, `SignInRequest`, `StepUpRequest`, `PasswordChange`,
// `RenameRequest`): any bytes are read or refused without a panic, and a
// well-formed body reads back as written.
// Record: docs/build-records/2026-12-07-proptest-first-targets.md

use proptest::prelude::*;
use secrecy::ExposeSecret;

use super::*;
use crate::prop::{CASES, config, timed};

// Bytes that look like the bodies: JSON punctuation, the field names, and
// arbitrary text between them.
fn jsonish() -> impl Strategy<Value = Vec<u8>> {
    prop::collection::vec(
        prop_oneof![
            Just(b"{".to_vec()),
            Just(b"}".to_vec()),
            Just(b"\"".to_vec()),
            Just(b":".to_vec()),
            Just(b",".to_vec()),
            Just(b"\"code\"".to_vec()),
            Just(b"\"password\"".to_vec()),
            Just(b"\"pass\"".to_vec()),
            Just(b"\"method\"".to_vec()),
            Just(b"\"path\"".to_vec()),
            Just(b"\"name\"".to_vec()),
            Just(b"null".to_vec()),
            Just(b"\\u0000".to_vec()),
            prop::collection::vec(any::<u8>(), 0..6),
        ],
        0..24,
    )
    .prop_map(|parts| parts.concat())
}

// A JSON object with the bodies' field names and hostile values (any text,
// numbers, null, nesting), whole or cut anywhere: the bytes that reach each
// field's own reading, which random bytes almost never do.
fn objects() -> impl Strategy<Value = Vec<u8>> {
    let value = prop_oneof![
        "\\PC{0,12}".prop_map(serde_json::Value::from),
        any::<i64>().prop_map(serde_json::Value::from),
        any::<bool>().prop_map(serde_json::Value::from),
        Just(serde_json::Value::Null),
        prop::collection::vec("\\PC{0,6}", 0..3).prop_map(serde_json::Value::from),
    ];
    let key = prop::sample::select(vec![
        "code", "password", "pass", "method", "path", "name", "x",
    ]);
    (
        prop::collection::vec((key, value), 0..6),
        any::<prop::sample::Index>(),
        any::<bool>(),
    )
        .prop_map(|(pairs, cut, whole)| {
            let map: serde_json::Map<String, serde_json::Value> =
                pairs.into_iter().map(|(k, v)| (k.to_owned(), v)).collect();
            let bytes = serde_json::to_vec(&map).unwrap();
            if whole {
                bytes
            } else {
                bytes[..cut.index(bytes.len() + 1)].to_vec()
            }
        })
}

fn each_body(bytes: &[u8]) -> Result<(), TestCaseError> {
    let (_, quick) = timed(|| {
        let _ = serde_json::from_slice::<ClaimRequest>(bytes);
        let _ = serde_json::from_slice::<SignInRequest>(bytes);
        let _ = serde_json::from_slice::<StepUpRequest>(bytes);
        let _ = serde_json::from_slice::<PasswordChange>(bytes);
        let _ = serde_json::from_slice::<RenameRequest>(bytes);
    });
    prop_assert!(quick);
    Ok(())
}

proptest! {
    #![proptest_config(config(CASES))]

    // Random bytes alone never reach a field of ours (serde refuses them at the
    // first byte), so they are mixed with JSON-like bytes and real objects.
    #[test]
    fn any_bytes_are_read_or_refused_without_a_panic(
        bytes in prop_oneof![prop::collection::vec(any::<u8>(), 0..200), jsonish(), objects()],
    ) {
        each_body(&bytes)?;
    }

    // Round trip: the bodies the pages send read back as sent, whatever the
    // text in them.
    #[test]
    fn a_well_formed_body_reads_back(a in "\\PC{0,40}", b in "\\PC{0,40}", c in "\\PC{0,40}") {
        let claim: ClaimRequest =
            serde_json::from_value(serde_json::json!({"code": a, "password": b})).unwrap();
        prop_assert_eq!(claim.code.expose_secret(), &a);
        prop_assert_eq!(claim.password.expose_secret(), &b);

        let step: StepUpRequest =
            serde_json::from_value(serde_json::json!({"password": a, "method": b, "path": c})).unwrap();
        prop_assert_eq!(step.password.expose_secret(), &a);
        prop_assert_eq!(&step.method, &b);
        prop_assert_eq!(&step.path, &c);

        let change: PasswordChange = serde_json::from_value(serde_json::json!({"password": c})).unwrap();
        prop_assert_eq!(change.password.expose_secret(), &c);

        let rename: RenameRequest = serde_json::from_value(serde_json::json!({"name": a})).unwrap();
        prop_assert_eq!(&rename.name, &a);

        let sign_in: SignInRequest = serde_json::from_value(serde_json::json!({"password": b})).unwrap();
        prop_assert_eq!(sign_in.password.expose_secret(), &b);
    }

    // A body without its required field is refused, never read with a blank.
    #[test]
    fn a_body_missing_its_password_is_refused(a in "\\PC{0,20}") {
        let claim = serde_json::from_value::<ClaimRequest>(serde_json::json!({"code": a}));
        prop_assert!(claim.is_err());
        let sign_in = serde_json::from_value::<SignInRequest>(serde_json::json!({"pass": a}));
        prop_assert!(sign_in.is_err());
        let change = serde_json::from_value::<PasswordChange>(serde_json::json!({"pass": a}));
        prop_assert!(change.is_err());
        let rename = serde_json::from_value::<RenameRequest>(serde_json::json!({"names": a}));
        prop_assert!(rename.is_err());
        let step = serde_json::from_value::<StepUpRequest>(serde_json::json!({"password": a, "method": "POST"}));
        prop_assert!(step.is_err());
    }
}
