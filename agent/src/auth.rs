//! Controller authentication, bound to the DTLS session.
//!
//! 1. Host sends `hello { salt, iter, nonce, totp }` over the (encrypted) control channel.
//! 2. Controller derives K = PBKDF2-SHA256(password, salt, iter) and sends
//!    proof = HMAC-SHA256(K, "remotedesk-auth-v1|nonce|hostFp|clientFp|totpCode").
//! 3. Host recomputes the HMAC with the fingerprints *it* negotiated.
//!
//! The password never crosses the network, and because each side mixes in the DTLS certificate
//! fingerprints it actually sees, a man-in-the-middle (e.g. a compromised signaling server that
//! swaps the SDP) produces a mismatch and is rejected.

use crate::config::{Config, hex, unhex};
use hmac::{Hmac, KeyInit, Mac};
use sha2::Sha256;
use std::time::{SystemTime, UNIX_EPOCH};

pub fn sdp_fingerprint(sdp: &str) -> Option<String> {
    sdp.lines()
        .find_map(|l| l.trim().strip_prefix("a=fingerprint:"))
        .map(|v| v.trim().to_ascii_lowercase())
}

pub fn hello(cfg: &Config, nonce: &[u8]) -> serde_json::Value {
    serde_json::json!({
        "t": "hello",
        "salt": cfg.pw_salt,
        "iter": cfg.pw_iterations,
        "nonce": hex(nonce),
        "totp": cfg.totp_secret.is_some(),
    })
}

fn now_step() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs() / 30
}

pub fn totp(secret: &[u8], step: u64) -> String {
    let mut mac = <Hmac<sha1::Sha1> as KeyInit>::new_from_slice(secret).expect("hmac key");
    mac.update(&step.to_be_bytes());
    let h = mac.finalize().into_bytes();
    let off = (h[h.len() - 1] & 0x0f) as usize;
    let bin = u32::from_be_bytes([h[off] & 0x7f, h[off + 1], h[off + 2], h[off + 3]]);
    format!("{:06}", bin % 1_000_000)
}

/// Returns Some(totp_step_used) on success (0 when 2FA is off).
pub fn verify(
    cfg: &Config,
    nonce: &[u8],
    host_fp: &str,
    client_fp: &str,
    proof_hex: &str,
    last_totp_step: u64,
) -> Option<u64> {
    let key = unhex(cfg.pw_key.as_deref()?)?;
    let proof = unhex(proof_hex)?;
    let candidates: Vec<(String, u64)> = match &cfg.totp_secret {
        Some(s) => {
            let secret = unhex(s)?;
            let now = now_step();
            [now - 1, now, now + 1]
                .into_iter()
                .filter(|&st| st > last_totp_step) // no code reuse
                .map(|st| (totp(&secret, st), st))
                .collect()
        }
        None => vec![(String::new(), 0)],
    };
    for (code, step) in candidates {
        let mut mac = <Hmac<Sha256> as KeyInit>::new_from_slice(&key).ok()?;
        mac.update(format!("remotedesk-auth-v1|{}|{}|{}|{}", hex(nonce), host_fp, client_fp, code).as_bytes());
        if mac.verify_slice(&proof).is_ok() {
            return Some(step);
        }
    }
    None
}

pub fn base32(data: &[u8]) -> String {
    const A: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
    let mut out = String::new();
    let (mut buf, mut bits) = (0u32, 0);
    for &b in data {
        buf = (buf << 8) | b as u32;
        bits += 8;
        while bits >= 5 {
            out.push(A[((buf >> (bits - 5)) & 31) as usize] as char);
            bits -= 5;
        }
    }
    if bits > 0 {
        out.push(A[((buf << (5 - bits)) & 31) as usize] as char);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rfc6238_vector() {
        // RFC 6238 SHA-1 test: T = 59s -> step 1 -> 94287082 (8 digits) -> 287082 (6 digits)
        assert_eq!(totp(b"12345678901234567890", 1), "287082");
    }
    #[test]
    fn base32_known() {
        assert_eq!(base32(b"foobar"), "MZXW6YTBOI");
    }
}
