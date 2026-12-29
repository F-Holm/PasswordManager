//! Building, encoding and decoding accounts.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use pm_crypto::SecretBytes;
use pm_model::{Account, AccountError, DecodeError, FieldKind};
use proptest::prelude::*;

type OwnedField = (u8, String, String);

fn build(description: &str, fields: &[OwnedField]) -> Result<Account, AccountError> {
    fields
        .iter()
        .fold(
            Account::builder(description),
            |builder, (kind, name, value)| builder.field(FieldKind::from_code(*kind), name, value),
        )
        .build()
}

fn contents(account: &Account) -> (String, Vec<OwnedField>) {
    let fields = account
        .fields()
        .map(|f| (f.kind.code(), f.name.to_owned(), f.value.to_owned()))
        .collect();
    (account.description().to_owned(), fields)
}

fn decode(description: &[u8], fields: &[u8]) -> Result<Account, DecodeError> {
    Account::decode(description, SecretBytes::copy_from(fields).unwrap())
}

fn encode(account: &Account) -> (Vec<u8>, Vec<u8>) {
    (
        account.encode_description().unwrap().as_slice().to_vec(),
        account.encoded_fields().to_vec(),
    )
}

/// Up to 16 characters without NULs, so at most 64 bytes.
fn text() -> impl Strategy<Value = String> {
    "[^\\x00]{0,16}"
}

fn fields() -> impl Strategy<Value = Vec<OwnedField>> {
    prop::collection::vec((any::<u8>(), text(), ".{0,300}"), 0..20)
}

proptest! {
    #[test]
    fn decoding_restores_what_was_encoded(description in text(), fields in fields()) {
        let account = build(&description, &fields).unwrap();
        prop_assert_eq!(contents(&account), (description, fields));

        let (encoded_description, encoded_fields) = encode(&account);
        let decoded = decode(&encoded_description, &encoded_fields).unwrap();
        prop_assert_eq!(contents(&decoded), contents(&account));
    }

    /// There is one encoding per account, so whatever decodes at all must
    /// encode to the same bytes again.
    #[test]
    fn altered_encodings_fail_or_stay_canonical(
        fields in fields(),
        changes in prop::collection::vec((0_usize..600, any::<u8>()), 1..4),
    ) {
        let (description, mut encoded) = encode(&build("x", &fields).unwrap());
        for (position, byte) in changes {
            encoded[position] = byte;
        }
        if let Ok(account) = decode(&description, &encoded) {
            let (_, owned) = contents(&account);
            let rebuilt = build("x", &owned).unwrap();
            prop_assert_eq!(rebuilt.encoded_fields(), encoded.as_slice());
        }
    }

    #[test]
    fn arbitrary_bytes_never_panic(mut noise in prop::collection::vec(any::<u8>(), 0..5000)) {
        let _ = decode(&[0; 128], &noise);
        // Past the size and version checks, into the parser itself.
        noise.resize(4096, 0);
        noise[..5].copy_from_slice(&[1, 3, 0, 0, 0]);
        let _ = decode(&[0; 128], &noise);
    }
}

#[test]
fn the_encoding_is_the_documented_one() {
    let (description, fields) = encode(
        &Account::builder("Bank")
            .field(FieldKind::EMAIL, "user", "me")
            .build()
            .unwrap(),
    );
    let mut expected_description = b"Bank".to_vec();
    expected_description.resize(128, 0);
    assert_eq!(description, expected_description);

    let mut expected = vec![1, 1, 0, 0, 0, 1];
    expected.extend(b"user");
    expected.resize(6 + 64, 0);
    expected.extend([2, 0, 0, 0]);
    expected.extend(b"me");
    expected.resize(4096, 0);
    assert_eq!(fields, expected);
}

#[test]
fn limits_are_inclusive() {
    let value = "v".repeat(64 << 10);
    let account = Account::builder(&"d".repeat(128))
        .field(FieldKind::NOTE, &"n".repeat(64), &value)
        .build()
        .unwrap();
    let (description, fields) = encode(&account);
    assert!(fields.len().is_power_of_two());
    assert_eq!(
        contents(&decode(&description, &fields).unwrap()),
        contents(&account)
    );
}

#[test]
fn building_reports_which_limit_was_exceeded() {
    let field = |name: &str, value: &str| {
        vec![
            (0, "ok".to_owned(), String::new()),
            (0, name.to_owned(), value.to_owned()),
        ]
    };
    let error = |description: &str, fields: &[OwnedField]| build(description, fields).unwrap_err();

    assert_eq!(
        error(&"d".repeat(129), &[]),
        AccountError::DescriptionTooLong
    );
    // The limit counts bytes, not characters.
    assert_eq!(
        error(&"ñ".repeat(65), &[]),
        AccountError::DescriptionTooLong
    );
    assert_eq!(error("a\0b", &[]), AccountError::DescriptionContainsNul);
    assert_eq!(
        error("", &field(&"n".repeat(65), "")),
        AccountError::FieldNameTooLong(1)
    );
    assert_eq!(
        error("", &field("a\0", "")),
        AccountError::FieldNameContainsNul(1)
    );
    assert_eq!(
        error("", &field("", &"v".repeat((64 << 10) + 1))),
        AccountError::FieldValueTooLong(1)
    );
    let many = vec![(0, String::new(), "v".repeat(64 << 10)); 16];
    assert_eq!(error("", &many), AccountError::TooLarge);
}

#[test]
fn malformed_encodings_are_rejected() {
    let (description, valid) = encode(
        &Account::builder("x")
            .field(FieldKind::TEXT, "name", "value")
            .build()
            .unwrap(),
    );
    let rejects = |what: &str, change: &dyn Fn(&mut Vec<u8>)| {
        let mut altered = valid.clone();
        change(&mut altered);
        assert!(
            matches!(
                decode(&description, &altered),
                Err(DecodeError::Malformed(_))
            ),
            "{what}"
        );
    };
    rejects("empty", &|e| e.clear());
    rejects("size is not a power of two", &|e| e.push(0));
    rejects("more padding than needed", &|e| e.resize(8192, 0));
    rejects("larger than the maximum", &|e| e.resize(2 << 20, 0));
    rejects("unknown version", &|e| e[0] = 2);
    rejects("missing field", &|e| e[1] = 100);
    rejects("absurd field count", &|e| e[1..5].fill(0xff));
    rejects("name continues after a NUL", &|e| e[6 + 63] = b'x');
    rejects("name is not UTF-8", &|e| e[6] = 0xff);
    rejects("value longer than the data", &|e| e[72] = 1);
    rejects("absurd value size", &|e| e[70..74].fill(0xff));
    rejects("value is not UTF-8", &|e| e[74] = 0xff);
    rejects("data in the padding", &|e| e[4095] = 1);

    assert!(decode(&description[1..], &valid).is_err());
    let mut continued = description.clone();
    continued[127] = b'x';
    assert!(decode(&continued, &valid).is_err());
    let mut not_utf8 = description.clone();
    not_utf8[0] = 0xff;
    assert!(decode(&not_utf8, &valid).is_err());
}

#[test]
fn unknown_field_kinds_are_kept() {
    let kind = FieldKind::from_code(200);
    let account = Account::builder("x").field(kind, "a", "b").build().unwrap();
    let (description, fields) = encode(&account);
    let decoded = decode(&description, &fields).unwrap();
    assert_eq!(decoded.field_count(), 1);
    assert_eq!(decoded.fields().next().unwrap().kind, kind);
}

#[test]
fn debug_output_hides_the_contents() {
    let builder = Account::builder("Bank").field(FieldKind::TEXT, "pin", "1234");
    let account = builder.clone().build().unwrap();
    let field = account.fields().next().unwrap();
    for output in [
        format!("{builder:?}"),
        format!("{account:?}"),
        format!("{field:?}"),
    ] {
        for secret in ["Bank", "pin", "1234"] {
            assert!(!output.contains(secret), "{output}");
        }
    }
}

/// The data may end inside any part of a field.
#[test]
fn fields_cut_off_by_the_end_of_the_data_are_rejected() {
    // Version, count, and what a field takes besides its value.
    const HEADER: usize = 1 + 4;
    const OVERHEAD: usize = 1 + 64 + 4;
    let with_room_for_the_second = |room: usize| {
        let value_size = 4096 - HEADER - OVERHEAD - room;
        let mut encoded = vec![0; 4096];
        encoded[..HEADER].copy_from_slice(&[1, 2, 0, 0, 0]);
        encoded[HEADER + 65..HEADER + OVERHEAD]
            .copy_from_slice(&u32::try_from(value_size).unwrap().to_le_bytes());
        decode(&[0; 128], &encoded)
    };
    for room in 0..OVERHEAD {
        assert!(
            matches!(
                with_room_for_the_second(room),
                Err(DecodeError::Malformed(_))
            ),
            "{room} bytes"
        );
    }
    assert_eq!(with_room_for_the_second(OVERHEAD).unwrap().field_count(), 2);
}
