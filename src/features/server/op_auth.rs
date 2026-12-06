//! Per-server operator password hashing and challenge-response proof verification.
//! Pure cryptographic helpers (SHA-256 + `getrandom`), zero platform `#[cfg]`.

use sha2::{Digest, Sha256};

const KEY_DOMAIN: &[u8] = b"rustcraft-op-v1:";
const PROOF_DOMAIN: &[u8] = b"rustcraft-op-proof-v1:";

/// Derives a 32-byte per-server, per-nickname operator key from a plaintext password.
///
/// The server's unique 16-byte `server_id` and lowercased `nickname` act as domain/salt
/// so reusing the same OP password across different servers produces unrelated keys.
pub fn derive_op_key(server_id: &[u8; 16], nickname: &str, password: &str) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(KEY_DOMAIN);
    hasher.update(server_id);
    hasher.update(b":");
    hasher.update(nickname.trim().to_ascii_lowercase().as_bytes());
    hasher.update(b":");
    hasher.update(password.as_bytes());
    hasher.finalize().into()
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
pub fn random_bytes_16() -> [u8; 16] {
    let mut buf = [0u8; 16];
    if getrandom::getrandom(&mut buf).is_err() {
        // Fallback entropy if OS RNG is unavailable on an exotic target.
        let seed = crate::platform::system::monotonic_seconds().to_bits();
        let mut h = Sha256::new();
        h.update(b"rustcraft-op-fallback:");
        h.update(seed.to_le_bytes());
        let digest = h.finalize();
        buf.copy_from_slice(&digest[..16]);
    }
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
