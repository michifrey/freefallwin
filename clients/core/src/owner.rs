//! Proof that this app started the brain (public #958). The app puts a fresh
//! random token in the brain's environment (`FREEFALL_OWNER_TOKEN`); each
//! session then proves it with a fresh nonce and an HMAC, and checks the
//! brain's own proof in return. The token never crosses the socket. A brain
//! with a token serves only that app, and only that app may ask for Drive.

use sha2::{Digest, Sha256};

/// The brain's environment variable for the token.
pub const TOKEN_ENV: &str = "FREEFALL_OWNER_TOKEN";
const APP_ROLE: &str = "freefall owner app\n";
const BRAIN_ROLE: &str = "freefall owner brain\n";

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// 32 random bytes as hex, for a token or a nonce.
pub fn random_hex() -> Result<String, String> {
    let mut b = [0u8; 32];
    getrandom::fill(&mut b).map_err(|e| format!("no random numbers from the system: {e}"))?;
    Ok(hex(&b))
}

/// HMAC-SHA256 (RFC 2104) as hex.
fn hmac(key: &[u8], message: &[u8]) -> String {
    let mut block = [0u8; 64];
    if key.len() > block.len() {
        block[..32].copy_from_slice(&Sha256::digest(key));
    } else {
        block[..key.len()].copy_from_slice(key);
    }
    let inner = Sha256::new()
        .chain_update(block.map(|b| b ^ 0x36))
        .chain_update(message)
        .finalize();
    hex(&Sha256::new()
        .chain_update(block.map(|b| b ^ 0x5c))
        .chain_update(inner)
        .finalize())
}

/// What the app sends with `nonce` in session.create.
pub fn app_proof(token: &str, nonce: &str) -> String {
    hmac(token.as_bytes(), format!("{APP_ROLE}{nonce}").as_bytes())
}

/// Whether `proof` (from session.created) shows the brain holds the token.
pub fn brain_proved(token: &str, nonce: &str, proof: &str) -> bool {
    let want = hmac(token.as_bytes(), format!("{BRAIN_ROLE}{nonce}").as_bytes());
    // Constant time over the whole length.
    want.len() == proof.len() && want.bytes().zip(proof.bytes()).fold(0, |a, (x, y)| a | (x ^ y)) == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hmac_matches_rfc_4231() {
        assert_eq!(
            hmac(b"Jefe", b"what do ya want for nothing?"),
            "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
        );
        assert_eq!(
            hmac(&[0xaa; 131], b"Test Using Larger Than Block-Size Key - Hash Key First"),
            "60e431591ee0b67f0d8a26aacbf5b77f8e0bc6213728c5140546040f0ee37f54"
        );
    }

    #[test]
    fn each_side_proves_its_own_role() {
        let (token, nonce) = (random_hex().unwrap(), random_hex().unwrap());
        assert_eq!(token.len(), 64);
        assert_ne!(token, nonce);
        let brain = hmac(token.as_bytes(), format!("{BRAIN_ROLE}{nonce}").as_bytes());
        assert!(brain_proved(&token, &nonce, &brain));
        assert!(
            !brain_proved(&token, &nonce, &app_proof(&token, &nonce)),
            "never replayed"
        );
        assert!(!brain_proved(&token, &nonce, ""));
    }
}
