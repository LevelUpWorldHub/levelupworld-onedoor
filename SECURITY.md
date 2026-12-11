# Security: what is post-quantum protected, and what is not

OneDoor composes maintained, standard primitives. It does not invent cryptography.

| Purpose | Algorithm | Crate (version) |
| --- | --- | --- |
| Key encapsulation (FIPS 203) | ML-KEM-768 | RustCrypto `ml-kem` 0.3.7 |
| Signatures (FIPS 204) | ML-DSA-65 | RustCrypto `ml-dsa` 0.1.3 |
| Classical half of the hybrid KEM | X25519 | `x25519-dalek` 3.0.0 |
| Classical half of the hybrid signature | Ed25519 (strict verify) | `ed25519-dalek` 3.0.0 |
| Authenticated encryption | AES-256-GCM, 96-bit random nonce | `aes-gcm` 0.11.1 |
| Key derivation | HKDF-SHA-256 | `hkdf` 0.13.0, `sha2` 0.11.3 |

The RustCrypto ML-KEM and ML-DSA crates have not had an independent security audit. They are pure-Rust implementations of the final FIPS 203/204 standards.

## Hybrid constructions

- **Hybrid KEM:** `key = HKDF-SHA256(salt = "onedoor-hybrid-kem-v1:mlkem768+x25519", ikm = ss_mlkem || ss_x25519, info = SHA256(ct_mlkem || eph_x25519 || ek_mlkem || pk_x25519))`. Recovering the key needs breaking both ML-KEM-768 and X25519. This is a simple concatenate-then-KDF combiner in the style of current hybrid drafts. It is not X-Wing and not a standardized TLS group.
- **Hybrid signature:** a message is valid only if both the ML-DSA-65 and the Ed25519 signature verify.

## At rest

- **Public graph (`store/onedoor.rl`):** not encrypted, on purpose. It holds only public program rules and citations.
- **Saved cases (`runtime/cases.rl`, opt-in only):**
  - `household_size`, `annual_income` and `flags` are encrypted per field with AES-256-GCM under a 256-bit data key (DEK). The AAD is `case_id|field`, so a ciphertext moved to another record or field fails to decrypt.
  - The DEK is wrapped with the hybrid KEM to the key ring's public key and stored as a `:KeyWrap` node.
  - `state`, `consent`, `lawful_basis`, timestamps and result program ids stay in plaintext so the Monitor can enforce policy without decrypting.
- **Audit ledger (`runtime/audit.rl`):** every row carries its SHA-256 content hash and the previous row's hash, and is signed (ML-DSA-65 + Ed25519) over `seq|hash|prev_hash`. `onedoor audit verify` detects edited content, forged signatures and deleted rows. The ledger is tamper-evident but not encrypted. It holds no personal data: requests are logged as digests and counts.
- **Keys (`keys/keys.json`):** the seeds sit in a plain JSON file with mode 0600, gitignored. There is no HSM or OS keychain, and no passphrase. Anyone who can read this file can decrypt saved cases and sign ledger rows. A deployment would need a KMS, an HSM or sealed storage.
- **Relate itself:** Relate's own store files and WAL are not encrypted by Relate. OneDoor encrypts the sensitive values before they reach Relate.

## In transit

- **`/api/secure/hello` and `/api/secure/screen`:** an app-layer hybrid channel.
  - The server's static hybrid KEM key is signed with its ML-DSA-65 + Ed25519 key. Clients pin the verifying key, so a swapped key is refused.
  - Each request carries a fresh encapsulation. The request and the response are sealed with AES-256-GCM under the derived key.
  - Tests cover the round trip, a swapped key, a forged hello and a tampered body.
- **Gaps in that channel:**
  - no replay cache;
  - no forward secrecy if the server's static KEM key leaks later;
  - it rides on plain HTTP.
- **Not PQC-protected:**
  - the browser UI (`/` and `/api/screen`), which uses plain HTTP and is meant for loopback (127.0.0.1) only. Browsers have no ML-KEM API exposed to page JavaScript, so the UI does not use the secure channel;
  - Relate's own MCP, Bolt and HTTP surfaces (`relate serve`), which are not PQC. Use them on loopback or behind a PQC-capable TLS terminator;
  - TLS itself: OneDoor does not terminate TLS. For a hosted deployment, put it behind a reverse proxy that offers the hybrid `X25519MLKEM768` TLS group (for example a current OpenSSL 3.5+ or BoringSSL-based proxy). Hybrid PQC-TLS is not built in.

## Enforcement

The Monitor agent runs these checks:

| When | Checks |
| --- | --- |
| Startup | Key ring present; compliance rules map well-formed; audit chain and signatures valid. |
| Every ingest | Citations present; thresholds in range; known conditions; no personal-data fields in public records. |
| Every API call | Field allowlist; direct identifiers blocked; flag allowlist; consent before saving. |
| Every case write and scan | Sensitive fields encrypted; no fields outside the allowlist; consent and lawful-basis tags; 30-day retention. |
| CI | `cargo test`, then `onedoor monitor`, on push and pull request. There are no schedules. |

Each violation becomes a self-heal proposal, and fixes are applied only after approval. Integrity failures always escalate to a human.
