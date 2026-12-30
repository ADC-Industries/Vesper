//! Signing in with a site's admin password from a computer that isn't paired (Vesper Site
//! Manager on another PC of the network), without sending the password: such a computer talks
//! plain HTTP to the server, so whoever listens must learn nothing they could try passwords
//! against.
//!
//! SPAKE2 (a password-authenticated key exchange, the RustCrypto crate) over the Argon2id hash
//! the server keeps:
//!
//! 1. The server offers its half ([`ServerLogin::start`]) and how the password is hashed.
//! 2. The client hashes the typed password the same way and answers with its half and a proof
//!    that it has the same key ([`answer`]).
//! 3. The server checks the proof ([`ServerLogin::finish`]): one guess for each offer. Its own
//!    proof goes back, so the client knows it reached a server that knows the password's hash.
//!
//! Both sides derive the session's token from the shared key: neither message carries it. (The
//! requests afterwards do, as a paired client's carry its key.)

use argon2::password_hash::{PasswordHash, SaltString};
use argon2::{Algorithm, Argon2, Params, Version};
use hkdf::Hkdf;
use sha2::Sha256;
use spake2::{Ed25519Group, Identity, Password, Spake2};

/// A session token made here starts with this.
pub const TOKEN_PREFIX: &str = "vlogin1-";

/// The most a client spends on the hash a server asks for (a server's own is 19 MiB, 2 passes).
const MEMORY_KIB_MAX: u32 = 256 * 1024;
const PASSES_MAX: u32 = 10;
const LANES_MAX: u32 = 8;

const CLIENT: &[u8] = b"vesper admin login: client";
const SERVER: &str = "vesper admin login: server ";

/// How the server's password hash was made (no secret: the salt and the costs).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hashing {
    /// The salt, as the hash string writes it.
    pub salt: String,
    /// Memory in KiB.
    pub memory_kib: u32,
    /// Passes.
    pub passes: u32,
    /// Lanes.
    pub lanes: u32,
}

/// The server's side of one sign-in.
pub struct ServerLogin {
    spake: Spake2<Ed25519Group>,
}

/// The server's first message.
#[derive(Clone, Debug)]
pub struct Offer {
    pub hashing: Hashing,
    pub message: Vec<u8>,
}

/// The client's answer, and what it expects and then uses.
pub struct Answer {
    pub message: Vec<u8>,
    pub proof: Vec<u8>,
    /// The proof the server gives back when it knows the password's hash too.
    pub server_proof: Vec<u8>,
    /// The session's token.
    pub token: String,
}

/// What the server gets from a right answer.
pub struct Accepted {
    /// Its own proof, for the client.
    pub proof: Vec<u8>,
    /// The session's token.
    pub token: String,
}

/// The two proofs and the token of a shared key.
fn derive(key: &[u8]) -> (Vec<u8>, Vec<u8>, String) {
    let h = Hkdf::<Sha256>::new(None, key);
    let part = |label: &str| {
        let mut b = [0u8; 32];
        h.expand(label.as_bytes(), &mut b)
            .expect("32 bytes are within HKDF's limit");
        b
    };
    let token: String = part("token").iter().map(|b| format!("{b:02x}")).collect();
    (
        part("client proof").to_vec(),
        part("server proof").to_vec(),
        format!("{TOKEN_PREFIX}{token}"),
    )
}

/// Constant-time comparison.
fn same(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |d, (x, y)| d | (x ^ y)) == 0
}

fn server_name(server_id: &str) -> Identity {
    Identity::new(format!("{SERVER}{server_id}").as_bytes())
}

impl ServerLogin {
    /// Starts a sign-in against `hash` (an Argon2id PHC string) at the server `server_id`.
    /// `None`: the hash can't be used.
    pub fn start(hash: &str, server_id: &str) -> Option<(ServerLogin, Offer)> {
        let h = PasswordHash::new(hash).ok()?;
        if h.algorithm != argon2::ARGON2ID_IDENT || h.version != Some(Version::V0x13.into()) {
            return None;
        }
        let p = Params::try_from(&h).ok()?;
        let secret = h.hash?;
        let (spake, message) = Spake2::<Ed25519Group>::start_b(
            &Password::new(secret.as_bytes()),
            &Identity::new(CLIENT),
            &server_name(server_id),
        );
        let hashing = Hashing {
            salt: h.salt?.as_str().to_string(),
            memory_kib: p.m_cost(),
            passes: p.t_cost(),
            lanes: p.p_cost(),
        };
        Some((ServerLogin { spake }, Offer { hashing, message }))
    }

    /// Checks the client's answer (`None`: not the password). It takes the sign-in: another
    /// guess needs a new one.
    pub fn finish(self, message: &[u8], proof: &[u8]) -> Option<Accepted> {
        let key = self.spake.finish(message).ok()?;
        let (client, server, token) = derive(&key);
        same(&client, proof).then_some(Accepted {
            proof: server,
            token,
        })
    }
}

/// The client's answer to `offer` from the server `server_id`, with the password typed.
pub fn answer(password: &str, server_id: &str, offer: &Offer) -> Result<Answer, String> {
    let h = &offer.hashing;
    if h.memory_kib > MEMORY_KIB_MAX || h.passes > PASSES_MAX || h.lanes > LANES_MAX {
        return Err("the server asks for more work than a Vesper server does".into());
    }
    let salt = SaltString::from_b64(&h.salt).map_err(|e| format!("the server's salt: {e}"))?;
    let mut raw = [0u8; argon2::password_hash::Salt::MAX_LENGTH];
    let raw = salt
        .decode_b64(&mut raw)
        .map_err(|e| format!("the server's salt: {e}"))?;
    let params = Params::new(h.memory_kib, h.passes, h.lanes, None)
        .map_err(|e| format!("the server's hashing: {e}"))?;
    let mut secret = [0u8; Params::DEFAULT_OUTPUT_LEN];
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
        .hash_password_into(password.as_bytes(), raw, &mut secret)
        .map_err(|e| e.to_string())?;
    let (spake, message) = Spake2::<Ed25519Group>::start_a(
        &Password::new(secret),
        &Identity::new(CLIENT),
        &server_name(server_id),
    );
    let key = spake
        .finish(&offer.message)
        .map_err(|_| "the server's answer isn't a sign-in".to_string())?;
    let (proof, server_proof, token) = derive(&key);
    Ok(Answer {
        message,
        proof,
        server_proof,
        token,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use argon2::password_hash::PasswordHasher;

    fn hash(password: &str) -> String {
        let salt = SaltString::encode_b64(&[7u8; 16]).unwrap();
        Argon2::default()
            .hash_password(password.as_bytes(), &salt)
            .unwrap()
            .to_string()
    }

    #[test]
    fn the_right_password_gives_both_sides_the_same_token() {
        let h = hash("correct horse");
        let (server, offer) = ServerLogin::start(&h, "srv-1").unwrap();
        let a = answer("correct horse", "srv-1", &offer).unwrap();
        let ok = server.finish(&a.message, &a.proof).unwrap();
        assert_eq!(ok.token, a.token);
        assert_eq!(ok.proof, a.server_proof);
        assert_ne!(a.proof, a.server_proof);
        assert!(a.token.starts_with(TOKEN_PREFIX) && a.token.len() == TOKEN_PREFIX.len() + 64);
        // Nothing sent says the token or the hash.
        let kept = PasswordHash::new(&h).unwrap().hash.unwrap();
        for sent in [&offer.message, &a.message, &a.proof, &ok.proof] {
            assert!(
                !sent
                    .windows(8)
                    .any(|w| kept.as_bytes().windows(8).any(|k| k == w))
            );
        }
    }

    #[test]
    fn a_wrong_password_another_server_or_a_changed_answer_is_refused() {
        let h = hash("correct horse");
        let start = || ServerLogin::start(&h, "srv-1").unwrap();
        let (server, offer) = start();
        let a = answer("correct horsf", "srv-1", &offer).unwrap();
        assert!(server.finish(&a.message, &a.proof).is_none());
        // The client believes it talks to another server (its answer passed on by someone).
        let (server, offer) = start();
        let a = answer("correct horse", "srv-2", &offer).unwrap();
        assert!(server.finish(&a.message, &a.proof).is_none());
        // An answer to an earlier offer, a proof changed, or no message at all.
        let (_, earlier) = start();
        let (server, _) = start();
        let a = answer("correct horse", "srv-1", &earlier).unwrap();
        assert!(server.finish(&a.message, &a.proof).is_none());
        let (server, offer) = start();
        let mut a = answer("correct horse", "srv-1", &offer).unwrap();
        a.proof[0] ^= 1;
        assert!(server.finish(&a.message, &a.proof).is_none());
        let (server, _) = start();
        assert!(server.finish(b"", b"").is_none());
    }

    #[test]
    fn a_server_that_does_not_know_the_password_cannot_prove_it() {
        let (server, offer) = ServerLogin::start(&hash("something else"), "srv-1").unwrap();
        let a = answer("correct horse", "srv-1", &offer).unwrap();
        // Whatever it answers, its key isn't the client's.
        let key = server.spake.finish(&a.message).unwrap();
        assert_ne!(derive(&key).1, a.server_proof);
    }

    #[test]
    fn a_server_cannot_ask_for_endless_work() {
        let (_, mut offer) = ServerLogin::start(&hash("correct horse"), "srv-1").unwrap();
        offer.hashing.memory_kib = MEMORY_KIB_MAX + 1;
        assert!(answer("correct horse", "srv-1", &offer).is_err());
        assert!(ServerLogin::start("not a hash", "srv-1").is_none());
    }
}
