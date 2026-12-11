//! Post-quantum + classical hybrid primitives for OneDoor.
//!
//! Nothing here is new cryptography. It only composes maintained crates:
//! - ML-KEM-768 (FIPS 203): RustCrypto `ml-kem` 0.3.7
//! - ML-DSA-65 (FIPS 204): RustCrypto `ml-dsa` 0.1.3
//! - X25519: `x25519-dalek` 3.0.0, Ed25519: `ed25519-dalek` 3.0.0
//! - AES-256-GCM: `aes-gcm` 0.11.1, HKDF-SHA-256: `hkdf` 0.13.0
//!
//! Hybrid KEM combiner: key = HKDF-SHA256(salt = LABEL, ikm = ss_mlkem || ss_x25519,
//! info = SHA256(ct_mlkem || eph_x25519 || ek_mlkem || pk_x25519)). An attacker must
//! break both ML-KEM-768 and X25519 to recover the key.
//! Hybrid signature: a message is valid only if BOTH the ML-DSA-65 and the Ed25519
//! signature verify.
use aes_gcm::{aead::{Aead, KeyInit, Payload}, Aes256Gcm, Nonce};
use base64::{engine::general_purpose::STANDARD as B64, Engine};
use ml_dsa::{Keypair as _, MlDsa65, Signature as DsaSig, Verifier as _, VerifyingKey as DsaVk};
use ml_kem::{kem::{Decapsulate, Encapsulate, KeyExport}, DecapsulationKey, EncapsulationKey, MlKem768};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::Path;

pub const KEM_LABEL: &[u8] = b"onedoor-hybrid-kem-v1:mlkem768+x25519";
pub const FIELD_PREFIX: &str = "enc:v1:";

#[derive(Debug)]
pub enum CryptoError { Format(String), Decrypt, BadSignature(&'static str), Io(String) }
impl std::fmt::Display for CryptoError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CryptoError::Format(s) => write!(f, "format error: {s}"),
            CryptoError::Decrypt => write!(f, "AES-256-GCM authentication failed (tampered or wrong key)"),
            CryptoError::BadSignature(which) => write!(f, "signature check failed: {which}"),
            CryptoError::Io(s) => write!(f, "io: {s}"),
        }
    }
}
impl std::error::Error for CryptoError {}
pub type CResult<T> = Result<T, CryptoError>;

pub fn random_bytes<const N: usize>() -> [u8; N] {
    let mut b = [0u8; N];
    getrandom::fill(&mut b).expect("OS randomness");
    b
}

pub fn sha256_hex(data: &[u8]) -> String { hex::encode(Sha256::digest(data)) }

/// Secret seeds. Stored only in the gitignored `keys/` directory.
#[derive(Serialize, Deserialize, Clone)]
pub struct KeySeeds { pub mlkem_seed: String, pub x25519: String, pub mldsa_seed: String, pub ed25519: String }

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct HybridPublicKey { pub mlkem_ek: String, pub x25519: String }

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct HybridVerifyingKey { pub mldsa: String, pub ed25519: String }

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct HybridCiphertext { pub mlkem_ct: String, pub x25519_eph: String }

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct HybridSignature { pub mldsa: String, pub ed25519: String }

pub struct KeyRing {
    dk: DecapsulationKey<MlKem768>,
    x_sk: x25519_dalek::StaticSecret,
    dsa: ml_dsa::SigningKey<MlDsa65>,
    ed: ed25519_dalek::SigningKey,
}

fn arr<const N: usize>(v: &[u8], what: &str) -> CResult<[u8; N]> {
    v.try_into().map_err(|_| CryptoError::Format(format!("{what}: expected {N} bytes, got {}", v.len())))
}
fn unhex(s: &str, what: &str) -> CResult<Vec<u8>> { hex::decode(s).map_err(|e| CryptoError::Format(format!("{what}: {e}"))) }
fn unb64(s: &str, what: &str) -> CResult<Vec<u8>> { B64.decode(s).map_err(|e| CryptoError::Format(format!("{what}: {e}"))) }

impl KeyRing {
    pub fn generate() -> Self { Self::from_seeds(&Self::new_seeds()).expect("fresh seeds are valid") }
    pub fn new_seeds() -> KeySeeds {
        KeySeeds {
            mlkem_seed: hex::encode(random_bytes::<64>()),
            x25519: hex::encode(random_bytes::<32>()),
            mldsa_seed: hex::encode(random_bytes::<32>()),
            ed25519: hex::encode(random_bytes::<32>()),
        }
    }
    pub fn from_seeds(s: &KeySeeds) -> CResult<Self> {
        let kem_seed: [u8; 64] = arr(&unhex(&s.mlkem_seed, "mlkem_seed")?, "mlkem_seed")?;
        let x: [u8; 32] = arr(&unhex(&s.x25519, "x25519")?, "x25519")?;
        let dsa_seed: [u8; 32] = arr(&unhex(&s.mldsa_seed, "mldsa_seed")?, "mldsa_seed")?;
        let ed: [u8; 32] = arr(&unhex(&s.ed25519, "ed25519")?, "ed25519")?;
        Ok(KeyRing {
            dk: DecapsulationKey::<MlKem768>::from_seed(kem_seed.into()),
            x_sk: x25519_dalek::StaticSecret::from(x),
            dsa: ml_dsa::SigningKey::<MlDsa65>::from_seed(&dsa_seed.into()),
            ed: ed25519_dalek::SigningKey::from_bytes(&ed),
        })
    }
    /// Load `dir/keys.json`, creating it (mode 0600) on first use.
    pub fn load_or_create(dir: &Path) -> CResult<Self> {
        let p = dir.join("keys.json");
        if p.exists() {
            let raw = std::fs::read_to_string(&p).map_err(|e| CryptoError::Io(e.to_string()))?;
            let seeds: KeySeeds = serde_json::from_str(&raw).map_err(|e| CryptoError::Format(e.to_string()))?;
            return Self::from_seeds(&seeds);
        }
        std::fs::create_dir_all(dir).map_err(|e| CryptoError::Io(e.to_string()))?;
        let seeds = Self::new_seeds();
        std::fs::write(&p, serde_json::to_string_pretty(&seeds).unwrap()).map_err(|e| CryptoError::Io(e.to_string()))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o600));
        }
        Self::from_seeds(&seeds)
    }
    pub fn public_key(&self) -> HybridPublicKey {
        HybridPublicKey {
            mlkem_ek: B64.encode(self.dk.encapsulation_key().to_bytes()),
            x25519: B64.encode(x25519_dalek::PublicKey::from(&self.x_sk).to_bytes()),
        }
    }
    pub fn verifying_key(&self) -> HybridVerifyingKey {
        HybridVerifyingKey {
            mldsa: B64.encode(self.dsa.verifying_key().encode()),
            ed25519: B64.encode(self.ed.verifying_key().to_bytes()),
        }
    }
    pub fn sign(&self, msg: &[u8]) -> HybridSignature {
        use ed25519_dalek::Signer as _;
        HybridSignature {
            mldsa: B64.encode(self.dsa.sign(msg).encode()),
            ed25519: B64.encode(self.ed.sign(msg).to_bytes()),
        }
    }
    pub fn decapsulate(&self, ct: &HybridCiphertext) -> CResult<[u8; 32]> {
        let ct_bytes = unb64(&ct.mlkem_ct, "mlkem_ct")?;
        let kem_ct = ml_kem::Ciphertext::<MlKem768>::try_from(ct_bytes.as_slice())
            .map_err(|_| CryptoError::Format("mlkem_ct length".into()))?;
        let ss_pq = self.dk.decapsulate(&kem_ct);
        let eph: [u8; 32] = arr(&unb64(&ct.x25519_eph, "x25519_eph")?, "x25519_eph")?;
        let ss_x = self.x_sk.diffie_hellman(&x25519_dalek::PublicKey::from(eph));
        Ok(combine(ss_pq.as_slice(), ss_x.as_bytes(), &ct_bytes, &eph, &self.public_key()))
    }
}

fn combine(ss_pq: &[u8], ss_x: &[u8], ct: &[u8], eph: &[u8], pk: &HybridPublicKey) -> [u8; 32] {
    let mut ikm = Vec::with_capacity(64);
    ikm.extend_from_slice(ss_pq);
    ikm.extend_from_slice(ss_x);
    let mut h = Sha256::new();
    h.update(ct); h.update(eph); h.update(pk.mlkem_ek.as_bytes()); h.update(pk.x25519.as_bytes());
    let info = h.finalize();
    let hk = hkdf::Hkdf::<Sha256>::new(Some(KEM_LABEL), &ikm);
    let mut okm = [0u8; 32];
    hk.expand(&info, &mut okm).expect("32 bytes is a valid HKDF length");
    okm
}

/// Encapsulate a fresh 32-byte key to a hybrid public key.
pub fn encapsulate(pk: &HybridPublicKey) -> CResult<(HybridCiphertext, [u8; 32])> {
    let ek_bytes = unb64(&pk.mlkem_ek, "mlkem_ek")?;
    let ek_arr = ml_kem::array::Array::try_from(ek_bytes.as_slice()).map_err(|_| CryptoError::Format("mlkem_ek length".into()))?;
    let ek = EncapsulationKey::<MlKem768>::new(&ek_arr).map_err(|_| CryptoError::Format("invalid ML-KEM key".into()))?;
    let (ct, ss_pq) = ek.encapsulate();
    let xpk: [u8; 32] = arr(&unb64(&pk.x25519, "x25519")?, "x25519")?;
    let eph = x25519_dalek::EphemeralSecret::random();
    let eph_pub = x25519_dalek::PublicKey::from(&eph).to_bytes();
    let ss_x = eph.diffie_hellman(&x25519_dalek::PublicKey::from(xpk));
    let ct_bytes: &[u8] = ct.as_ref();
    let key = combine(ss_pq.as_slice(), ss_x.as_bytes(), ct_bytes, &eph_pub, pk);
    Ok((HybridCiphertext { mlkem_ct: B64.encode(ct_bytes), x25519_eph: B64.encode(eph_pub) }, key))
}

pub fn verify(vk: &HybridVerifyingKey, msg: &[u8], sig: &HybridSignature) -> CResult<()> {
    let vk_bytes = unb64(&vk.mldsa, "mldsa vk")?;
    let enc = ml_dsa::EncodedVerifyingKey::<MlDsa65>::try_from(vk_bytes.as_slice()).map_err(|_| CryptoError::Format("mldsa vk length".into()))?;
    let dvk = DsaVk::<MlDsa65>::decode(&enc);
    let s = DsaSig::<MlDsa65>::try_from(unb64(&sig.mldsa, "mldsa sig")?.as_slice()).map_err(|_| CryptoError::BadSignature("ML-DSA-65 (malformed)"))?;
    dvk.verify(msg, &s).map_err(|_| CryptoError::BadSignature("ML-DSA-65"))?;
    let evk = ed25519_dalek::VerifyingKey::from_bytes(&arr(&unb64(&vk.ed25519, "ed vk")?, "ed vk")?).map_err(|_| CryptoError::Format("ed25519 vk".into()))?;
    let es = ed25519_dalek::Signature::from_bytes(&arr(&unb64(&sig.ed25519, "ed sig")?, "ed sig")?);
    evk.verify_strict(msg, &es).map_err(|_| CryptoError::BadSignature("Ed25519"))?;
    Ok(())
}

/// AES-256-GCM with a random 96-bit nonce; output = nonce || ciphertext+tag.
pub fn seal(key: &[u8; 32], aad: &[u8], pt: &[u8]) -> Vec<u8> {
    let c = Aes256Gcm::new_from_slice(key).expect("32-byte key");
    let nonce = random_bytes::<12>();
    #[allow(deprecated)]
    let mut out = c.encrypt(Nonce::from_slice(&nonce), Payload { msg: pt, aad }).expect("encrypt");
    let mut v = nonce.to_vec();
    v.append(&mut out);
    v
}
pub fn open(key: &[u8; 32], aad: &[u8], blob: &[u8]) -> CResult<Vec<u8>> {
    if blob.len() < 12 + 16 { return Err(CryptoError::Format("ciphertext too short".into())); }
    let c = Aes256Gcm::new_from_slice(key).expect("32-byte key");
    #[allow(deprecated)]
    c.decrypt(Nonce::from_slice(&blob[..12]), Payload { msg: &blob[12..], aad }).map_err(|_| CryptoError::Decrypt)
}

/// Encrypt one property value; AAD binds it to its record and field name.
pub fn encrypt_field(dek: &[u8; 32], record_id: &str, field: &str, value: &str) -> String {
    let aad = format!("{record_id}|{field}");
    format!("{FIELD_PREFIX}{}", B64.encode(seal(dek, aad.as_bytes(), value.as_bytes())))
}
pub fn decrypt_field(dek: &[u8; 32], record_id: &str, field: &str, stored: &str) -> CResult<String> {
    let b = stored.strip_prefix(FIELD_PREFIX).ok_or_else(|| CryptoError::Format("not an encrypted field".into()))?;
    let aad = format!("{record_id}|{field}");
    let pt = open(dek, aad.as_bytes(), &unb64(b, "field")?)?;
    String::from_utf8(pt).map_err(|e| CryptoError::Format(e.to_string()))
}
pub fn is_encrypted(v: &str) -> bool { v.starts_with(FIELD_PREFIX) }

/// A data-encryption key wrapped to a hybrid public key (ML-KEM-768 + X25519).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct WrappedKey { pub kem: HybridCiphertext, pub wrapped: String }

pub fn wrap_key(pk: &HybridPublicKey, dek: &[u8; 32]) -> CResult<WrappedKey> {
    let (kem, kek) = encapsulate(pk)?;
    Ok(WrappedKey { kem, wrapped: B64.encode(seal(&kek, b"onedoor-dek-wrap-v1", dek)) })
}
pub fn unwrap_key(ring: &KeyRing, w: &WrappedKey) -> CResult<[u8; 32]> {
    let kek = ring.decapsulate(&w.kem)?;
    arr(&open(&kek, b"onedoor-dek-wrap-v1", &unb64(&w.wrapped, "wrapped")?)?, "dek")
}
