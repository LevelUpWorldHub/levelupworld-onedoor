use onedoor::pqc::{self, KeyRing};
use onedoor::transit::{self, ClientSession};
use proptest::prelude::*;
use serde_json::json;

#[test]
fn hybrid_kem_round_trip() {
    let ring = KeyRing::generate();
    let (ct, k1) = pqc::encapsulate(&ring.public_key()).unwrap();
    assert_eq!(ring.decapsulate(&ct).unwrap(), k1);
    // ML-KEM-768 sizes: 1184-byte encapsulation key, 1088-byte ciphertext
    use base64::Engine;
    let b = base64::engine::general_purpose::STANDARD;
    assert_eq!(b.decode(&ring.public_key().mlkem_ek).unwrap().len(), 1184);
    assert_eq!(b.decode(&ct.mlkem_ct).unwrap().len(), 1088);
}

#[test]
fn kem_with_wrong_recipient_gives_different_key() {
    let a = KeyRing::generate();
    let b = KeyRing::generate();
    let (ct, k) = pqc::encapsulate(&a.public_key()).unwrap();
    // ML-KEM decapsulation with the wrong key returns an implicit-rejection key, never the real one
    let wrong = b.decapsulate(&ct);
    assert!(wrong.map(|w| w != k).unwrap_or(true));
}

#[test]
fn tampered_kem_ciphertext_changes_key() {
    let ring = KeyRing::generate();
    let (mut ct, k) = pqc::encapsulate(&ring.public_key()).unwrap();
    let mut raw = base64::Engine::decode(&base64::engine::general_purpose::STANDARD, &ct.mlkem_ct).unwrap();
    raw[10] ^= 1;
    ct.mlkem_ct = base64::Engine::encode(&base64::engine::general_purpose::STANDARD, raw);
    assert_ne!(ring.decapsulate(&ct).unwrap(), k);
}

#[test]
fn dek_wrap_unwrap_round_trip_and_wrong_ring_fails() {
    let ring = KeyRing::generate();
    let dek = pqc::random_bytes::<32>();
    let w = pqc::wrap_key(&ring.public_key(), &dek).unwrap();
    assert_eq!(pqc::unwrap_key(&ring, &w).unwrap(), dek);
    assert!(pqc::unwrap_key(&KeyRing::generate(), &w).is_err(), "another key ring must not unwrap the data key");
}

#[test]
fn field_encryption_round_trip_and_tamper_detection() {
    let dek = pqc::random_bytes::<32>();
    let enc = pqc::encrypt_field(&dek, "case1", "annual_income", "41000");
    assert!(pqc::is_encrypted(&enc) && !enc.contains("41000"));
    assert_eq!(pqc::decrypt_field(&dek, "case1", "annual_income", &enc).unwrap(), "41000");
    // flip one ciphertext character -> GCM tag fails
    let mut bytes = enc.clone().into_bytes();
    let n = bytes.len() - 5;
    bytes[n] = if bytes[n] == b'A' { b'B' } else { b'A' };
    assert!(pqc::decrypt_field(&dek, "case1", "annual_income", &String::from_utf8(bytes).unwrap()).is_err());
    // moving a ciphertext to another record or field is detected (AAD binding)
    assert!(pqc::decrypt_field(&dek, "case2", "annual_income", &enc).is_err());
    assert!(pqc::decrypt_field(&dek, "case1", "household_size", &enc).is_err());
}

#[test]
fn hybrid_signature_needs_both_halves() {
    let ring = KeyRing::generate();
    let vk = ring.verifying_key();
    let sig = ring.sign(b"row-7");
    pqc::verify(&vk, b"row-7", &sig).unwrap();
    assert!(pqc::verify(&vk, b"row-8", &sig).is_err(), "changed message");
    let other = KeyRing::generate().sign(b"row-7");
    let mut mixed = sig.clone(); mixed.mldsa = other.mldsa.clone();
    assert!(matches!(pqc::verify(&vk, b"row-7", &mixed), Err(pqc::CryptoError::BadSignature(_))), "bad ML-DSA half");
    let mut mixed = sig.clone(); mixed.ed25519 = other.ed25519;
    assert!(pqc::verify(&vk, b"row-7", &mixed).is_err(), "bad Ed25519 half");
}

#[test]
fn keyring_persists_and_reloads() {
    let dir = std::env::temp_dir().join(format!("onedoor-keys-{}", hex::encode(pqc::random_bytes::<4>())));
    let a = KeyRing::load_or_create(&dir).unwrap();
    let b = KeyRing::load_or_create(&dir).unwrap();
    assert_eq!(a.public_key(), b.public_key());
    assert_eq!(a.verifying_key(), b.verifying_key());
}

#[test]
fn transit_round_trip_and_rejections() {
    let server = KeyRing::generate();
    let hello = transit::server_hello(&server);
    let body = json!({"household_size": 2, "annual_income": 18000});
    let (sess, req) = ClientSession::seal(&hello, &server.verifying_key(), &body).unwrap();
    assert!(!req.body.contains("18000"));
    let (got, key) = transit::server_open(&server, &req).unwrap();
    assert_eq!(got, body);
    let resp = transit::server_seal(&key, &json!({"ok": 1}));
    assert_eq!(sess.open(&resp).unwrap(), json!({"ok": 1}));
    // a man-in-the-middle key is refused by the pinned verifying key
    let mitm = KeyRing::generate();
    assert!(ClientSession::seal(&transit::server_hello(&mitm), &server.verifying_key(), &body).is_err());
    // a hello whose KEM key was swapped fails the signature
    let mut forged = hello.clone(); forged.kem_pk = mitm.public_key();
    assert!(ClientSession::seal(&forged, &server.verifying_key(), &body).is_err());
    // tampered request body fails AES-GCM
    let mut bad = req.clone(); bad.body = base64::Engine::encode(&base64::engine::general_purpose::STANDARD, b"0123456789012345678901234567890123");
    assert!(transit::server_open(&server, &bad).is_err());
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]
    #[test]
    fn prop_field_round_trip(v in ".{0,200}", rec in "[a-f0-9]{1,16}") {
        let dek = pqc::random_bytes::<32>();
        let enc = pqc::encrypt_field(&dek, &rec, "flags", &v);
        prop_assert_eq!(pqc::decrypt_field(&dek, &rec, "flags", &enc).unwrap(), v);
    }
    #[test]
    fn prop_seal_open_round_trip(pt in proptest::collection::vec(any::<u8>(), 0..512), aad in proptest::collection::vec(any::<u8>(), 0..32)) {
        let k = pqc::random_bytes::<32>();
        let blob = pqc::seal(&k, &aad, &pt);
        prop_assert_eq!(pqc::open(&k, &aad, &blob).unwrap(), pt);
    }
}
