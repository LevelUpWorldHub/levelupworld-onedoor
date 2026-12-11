//! App-layer hybrid post-quantum channel between agents/clients and the OneDoor API.
//!
//! Each request carries a fresh hybrid KEM encapsulation (ML-KEM-768 + X25519) to the
//! server's static key; the derived key seals the request and the response with
//! AES-256-GCM. The server key is authenticated by a hybrid ML-DSA-65 + Ed25519 signature.
//! Limits (documented in SECURITY.md): no replay cache, no forward secrecy for the server's
//! static KEM key, and the underlying HTTP is plain (run it on loopback or behind TLS).
use crate::pqc::{self, HybridCiphertext, HybridPublicKey, HybridSignature, HybridVerifyingKey, KeyRing, CResult, CryptoError};
use base64::{engine::general_purpose::STANDARD as B64, Engine};
use serde::{Deserialize, Serialize};
use serde_json::Value as J;

const AAD_REQ: &[u8] = b"onedoor-transit-v1|request";
const AAD_RESP: &[u8] = b"onedoor-transit-v1|response";

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct ServerHello { pub kem_pk: HybridPublicKey, pub vk: HybridVerifyingKey, pub sig: HybridSignature }

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct SecureRequest { pub kem: HybridCiphertext, pub body: String }

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct SecureResponse { pub body: String }

fn hello_msg(pk: &HybridPublicKey) -> Vec<u8> { format!("onedoor-server-hello-v1|{}|{}", pk.mlkem_ek, pk.x25519).into_bytes() }

pub fn server_hello(ring: &KeyRing) -> ServerHello {
    let kem_pk = ring.public_key();
    ServerHello { sig: ring.sign(&hello_msg(&kem_pk)), vk: ring.verifying_key(), kem_pk }
}

/// Client side: verify the hello against a pinned verifying key, then seal a request.
pub struct ClientSession { key: [u8; 32] }
impl ClientSession {
    pub fn seal(hello: &ServerHello, pinned_vk: &HybridVerifyingKey, body: &J) -> CResult<(Self, SecureRequest)> {
        if &hello.vk != pinned_vk { return Err(CryptoError::BadSignature("server key is not the pinned key")); }
        pqc::verify(pinned_vk, &hello_msg(&hello.kem_pk), &hello.sig)?;
        let (kem, key) = pqc::encapsulate(&hello.kem_pk)?;
        let ct = pqc::seal(&key, AAD_REQ, body.to_string().as_bytes());
        Ok((ClientSession { key }, SecureRequest { kem, body: B64.encode(ct) }))
    }
    pub fn open(&self, resp: &SecureResponse) -> CResult<J> {
        let raw = B64.decode(&resp.body).map_err(|e| CryptoError::Format(e.to_string()))?;
        let pt = pqc::open(&self.key, AAD_RESP, &raw)?;
        serde_json::from_slice(&pt).map_err(|e| CryptoError::Format(e.to_string()))
    }
}

/// Server side: open a request; returns the body and the key to seal the response.
pub fn server_open(ring: &KeyRing, req: &SecureRequest) -> CResult<(J, [u8; 32])> {
    let key = ring.decapsulate(&req.kem)?;
    let raw = B64.decode(&req.body).map_err(|e| CryptoError::Format(e.to_string()))?;
    let pt = pqc::open(&key, AAD_REQ, &raw)?;
    Ok((serde_json::from_slice(&pt).map_err(|e| CryptoError::Format(e.to_string()))?, key))
}
pub fn server_seal(key: &[u8; 32], body: &J) -> SecureResponse {
    SecureResponse { body: B64.encode(pqc::seal(key, AAD_RESP, body.to_string().as_bytes())) }
}
