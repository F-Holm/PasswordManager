//! The export file format.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use pm_crypto::{KdfParams, Salt, Seal};
use pm_model::export::{
    ExportHeader, ExportKeyInfo, HEADER_SIZE, PayloadReader, PayloadWriter, payload_size,
};
use pm_model::{Account, AccountError, DecodeError, FieldKind};
use proptest::prelude::*;

fn header() -> ExportHeader {
    ExportHeader {
        key_info: ExportKeyInfo {
            salt: Salt::from_bytes([0xaa; 16]),
            kdf_params: KdfParams::new(0x0102, 3, 4).unwrap(),
        },
        seal: Seal {
            nonce: [0xbb; 12],
            tag: [0xcc; 16],
        },
    }
}

fn accounts() -> Vec<Account> {
    let long = "x".repeat(10_000);
    vec![
        Account::builder("first").build().unwrap(),
        Account::builder("second")
            .field(FieldKind::NOTE, "note", &long)
            .build()
            .unwrap(),
    ]
}

fn payload(accounts: &[Account]) -> Vec<u8> {
    let size = payload_size(accounts.iter().map(|a| a.encoded_fields().len())).unwrap();
    let mut payload = vec![0; size];
    let mut writer = PayloadWriter::new(&mut payload, accounts.len()).unwrap();
    for account in accounts {
        assert!(!writer.is_complete());
        writer.push(account).unwrap();
    }
    assert!(writer.is_complete());
    payload
}

#[test]
fn the_header_is_the_documented_one() {
    let mut expected = b"PMVAULTX\x01\0\0\0".to_vec();
    expected.extend([0xaa; 16]);
    expected.extend([2, 1, 0, 0, 3, 0, 0, 0, 4, 0, 0, 0]);
    expected.extend([0xbb; 12]);
    expected.extend([0xcc; 16]);
    assert_eq!(header().encode(), expected);
    assert_eq!(expected.len(), HEADER_SIZE);
    assert_eq!(ExportHeader::decode(&expected), Ok(header()));
    assert_eq!(
        header().key_info.context(),
        [b"vault.export".as_slice(), &expected[..40]].concat()
    );
}

#[test]
fn bad_headers_are_rejected() {
    let valid = header().encode();
    for len in 0..HEADER_SIZE {
        assert!(ExportHeader::decode(&valid[..len]).is_err());
    }
    let altered = |position: usize, byte| {
        let mut header = valid.clone();
        header[position] = byte;
        ExportHeader::decode(&header)
    };
    assert_eq!(altered(8, 2), Err(DecodeError::UnsupportedVersion(2)));
    assert!(matches!(altered(0, b'X'), Err(DecodeError::Malformed(_))));
    assert!(matches!(altered(8, 0), Err(DecodeError::Malformed(_))));
    // 4 GiB of memory, 0 passes, 255 lanes.
    for (position, byte) in [(31, 0xff), (32, 0), (36, 0xff)] {
        assert!(matches!(
            altered(position, byte),
            Err(DecodeError::Malformed(_))
        ));
    }
}

#[test]
fn a_payload_round_trips_in_order() {
    let payload = payload(&accounts());
    let read: Vec<_> = PayloadReader::new(&payload)
        .unwrap()
        .map(|account| account.unwrap().description().to_owned())
        .collect();
    assert_eq!(read, ["first", "second"]);
}

#[test]
fn truncated_or_extended_payloads_end_in_one_error() {
    let mut payload = payload(&accounts());
    let ends_in_error = |payload: &[u8]| match PayloadReader::new(payload) {
        Err(_) => true,
        Ok(mut reader) => reader.any(|a| a.is_err()) && reader.next().is_none(),
    };
    for len in (0..payload.len()).step_by(97) {
        assert!(ends_in_error(&payload[..len]), "{len} bytes");
    }
    payload.push(0);
    assert!(ends_in_error(&payload));
}

#[test]
fn a_payload_holds_only_what_it_was_sized_for() {
    let accounts = accounts();
    let too_large = Err(AccountError::TooLarge);
    assert_eq!(
        PayloadWriter::new(&mut [0; 3], 0).map(drop),
        too_large.clone()
    );

    let size = payload_size([accounts[0].encoded_fields().len()]).unwrap();
    let mut buffer = vec![0; size];
    let mut writer = PayloadWriter::new(&mut buffer, 1).unwrap();
    writer.push(&accounts[0]).unwrap();
    assert_eq!(writer.push(&accounts[0]), too_large.clone());

    // Ending in the description, the size and the fields.
    for size in [4 + 127, 4 + 128 + 3, size - 1] {
        let mut buffer = vec![0; size];
        let mut writer = PayloadWriter::new(&mut buffer, 1).unwrap();
        assert_eq!(writer.push(&accounts[0]), too_large.clone(), "{size}");
    }
}

#[test]
fn exports_have_a_maximum_size() {
    assert!(payload_size(vec![1 << 20; 200]).is_some());
    assert!(payload_size(vec![1 << 20; 256]).is_none());
    assert!(payload_size([usize::MAX, usize::MAX]).is_none());
}

proptest! {
    #[test]
    fn arbitrary_payloads_never_panic(noise in prop::collection::vec(any::<u8>(), 0..1000)) {
        if let Ok(reader) = PayloadReader::new(&noise) {
            prop_assert!(reader.take(2000).count() <= 2000);
        }
        let _ = ExportHeader::decode(&noise);
    }
}
