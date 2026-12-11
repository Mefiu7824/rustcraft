//! Per-server operator password hashing and challenge-response proof verification.
//! Pure cryptographic helpers (SHA-256 + `getrandom`), zero platform `#[cfg]`.

use sha2::{Digest, Sha256};

const KEY_DOMAIN: &[u8] = b"rustcraft-op-v2:";
const PROOF_DOMAIN: &[u8] = b"rustcraft-op-proof-v1:";
const KDF_ITERATIONS: u32 = 100_000;

fn hmac_sha256(key: &[u8], data: &[u8]) -> [u8; 32] {
    let mut key_block = [0u8; 64];
    if key.len() > 64 {
        let hashed = Sha256::digest(key);
        key_block[..32].copy_from_slice(&hashed);
    } else {
        key_block[..key.len()].copy_from_slice(key);
    }
    let mut ipad = [0x36u8; 64];
    let mut opad = [0x5Cu8; 64];
    for i in 0..64 {
        ipad[i] ^= key_block[i];
        opad[i] ^= key_block[i];
    }
    let mut inner = Sha256::new();
    inner.update(ipad);
    inner.update(data);
    let inner_hash = inner.finalize();

    let mut outer = Sha256::new();
    outer.update(opad);
    outer.update(inner_hash);
    outer.finalize().into()
}

/// Derives a 32-byte per-server, per-nickname operator key from a plaintext password
/// using PBKDF2-HMAC-SHA256 (100,000 iterations).
///
/// The server's unique 16-byte `server_id` and lowercased `nickname` act as domain/salt
/// so reusing the same OP password across different servers produces unrelated keys.
pub fn derive_op_key(server_id: &[u8; 16], nickname: &str, password: &str) -> [u8; 32] {
    let lower_nick = nickname.trim().to_ascii_lowercase();
    let mut salt = Vec::with_capacity(KEY_DOMAIN.len() + server_id.len() + 1 + lower_nick.len() + 4);
    salt.extend_from_slice(KEY_DOMAIN);
    salt.extend_from_slice(server_id);
    salt.push(b':');
    salt.extend_from_slice(lower_nick.as_bytes());
    // PBKDF2 block index 1 (big-endian u32)
    salt.extend_from_slice(&1u32.to_be_bytes());

    let pw = password.as_bytes();
    let mut u = hmac_sha256(pw, &salt);
    let mut out = u;
    for _ in 1..KDF_ITERATIONS {
        u = hmac_sha256(pw, &u);
        for i in 0..32 {
            out[i] ^= u[i];
        }
    }
    out
}

/// Computes a one-time challenge-response proof bound to a connection `nonce`.
pub fn compute_op_proof(nonce: &[u8; 16], op_key: &[u8; 32]) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(PROOF_DOMAIN);
    hasher.update(nonce);
    hasher.update(op_key);
    hasher.finalize().into()
}

/// Verifies a client's challenge-response proof in constant time.
pub fn verify_op_proof(nonce: &[u8; 16], stored_op_key: &[u8; 32], proof: &[u8; 32]) -> bool {
    let expected = compute_op_proof(nonce, stored_op_key);
    constant_time_eq_32(&expected, proof)
}

#[inline]
pub fn constant_time_eq_32(a: &[u8; 32], b: &[u8; 32]) -> bool {
    let mut diff = 0u8;
    for i in 0..32 {
        diff |= a[i] ^ b[i];
    }
    diff == 0
}

/// Generates 16 cryptographically random bytes for `server_id` or connection `nonce`.
/// Fails closed if the OS CSPRNG is unavailable instead of falling back to predictable clocks.
pub fn random_bytes_16() -> [u8; 16] {
    let mut buf = [0u8; 16];
    getrandom::getrandom(&mut buf)
        .expect("OS cryptographic random number generator is unavailable");
    buf
}

pub fn encode_hex(bytes: &[u8]) -> String {
    const LUT: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(LUT[(b >> 4) as usize] as char);
        out.push(LUT[(b & 0x0f) as usize] as char);
    }
    out
}

pub fn decode_hex_fixed<const N: usize>(hex: &str) -> Option<[u8; N]> {
    let s = hex.trim();
    if s.len() != N * 2 {
        return None;
    }
    let mut out = [0u8; N];
    let raw = s.as_bytes();
    for i in 0..N {
        let hi = hex_nibble(raw[i * 2])?;
        let lo = hex_nibble(raw[i * 2 + 1])?;
        out[i] = (hi << 4) | lo;
    }
    Some(out)
}

#[inline]
fn hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn derive_key_is_bound_to_server_id_and_case_insensitive_nick() {
        let s1 = [1u8; 16];
        let s2 = [2u8; 16];
        let k1 = derive_op_key(&s1, "Shieldziak", "my-secret");
        let k1_lower = derive_op_key(&s1, "shieldziak", "my-secret");
        let k2 = derive_op_key(&s2, "Shieldziak", "my-secret");
        let k3 = derive_op_key(&s1, "OtherUser", "my-secret");
        assert_eq!(k1, k1_lower);
        assert_ne!(k1, k2, "different servers must produce unrelated op keys");
        assert_ne!(k1, k3, "different nicknames must produce unrelated op keys");
    }

    #[test]
    fn proof_verification_succeeds_for_matching_nonce_and_rejects_replay() {
        let server_id = [7u8; 16];
        let nonce_a = [10u8; 16];
        let nonce_b = [11u8; 16];
        let key = derive_op_key(&server_id, "Admin", "hunter2");
        let proof_a = compute_op_proof(&nonce_a, &key);
        assert!(verify_op_proof(&nonce_a, &key, &proof_a));
        assert!(!verify_op_proof(&nonce_b, &key, &proof_a), "proof must not replay on another nonce");
        let wrong_key = derive_op_key(&server_id, "Admin", "wrong");
        assert!(!verify_op_proof(&nonce_a, &wrong_key, &proof_a));
    }

    #[test]
    fn hex_roundtrip_works_for_16_and_32_bytes() {
        let a = [0x01, 0x23, 0x45, 0x67, 0x89, 0xab, 0xcd, 0xef, 0, 1, 2, 3, 4, 5, 6, 0xff];
        let s = encode_hex(&a);
        assert_eq!(s.len(), 32);
        assert_eq!(decode_hex_fixed::<16>(&s), Some(a));
        assert_eq!(decode_hex_fixed::<16>("zz"), None);
    }
}
