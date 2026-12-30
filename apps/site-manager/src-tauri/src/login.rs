//! The client's side of a sign-in with a site's admin password ([`vesper_login`]): the password
//! is hashed and proved here, in the app; the page sends only the exchange's two values.

use protocol::AdminLoginOffer;
use serde::Serialize;

/// What the page sends, checks and then uses.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LoginAnswer {
    message: String,
    proof: String,
    /// The proof a server that knows the password's hash gives back.
    server_proof: String,
    /// The session's token.
    token: String,
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn unhex(s: &str) -> Option<Vec<u8>> {
    if !s.len().is_multiple_of(2) || !s.is_ascii() {
        return None;
    }
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).ok())
        .collect()
}

fn answer(password: &str, server_id: &str, offer: AdminLoginOffer) -> Result<LoginAnswer, String> {
    let offer = vesper_login::Offer {
        message: unhex(&offer.message).ok_or("the server's answer isn't a sign-in")?,
        hashing: vesper_login::Hashing {
            salt: offer.salt,
            memory_kib: offer.memory_kib,
            passes: offer.passes,
            lanes: offer.lanes,
        },
    };
    let a = vesper_login::answer(password, server_id, &offer)?;
    Ok(LoginAnswer {
        message: hex(&a.message),
        proof: hex(&a.proof),
        server_proof: hex(&a.server_proof),
        token: a.token,
    })
}

/// From the frontend: `invoke("admin_login_answer", { password, serverId, offer })`.
#[tauri::command]
pub async fn admin_login_answer(
    password: String,
    server_id: String,
    offer: AdminLoginOffer,
) -> Result<LoginAnswer, String> {
    tauri::async_runtime::spawn_blocking(move || answer(&password, &server_id, offer))
        .await
        .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An Argon2id hash of "correct horse", as a server keeps one.
    fn hash() -> String {
        use argon2::password_hash::{PasswordHasher, SaltString};
        let salt = SaltString::encode_b64(&[7u8; 16]).unwrap();
        argon2::Argon2::default()
            .hash_password(b"correct horse", &salt)
            .unwrap()
            .to_string()
    }

    #[test]
    fn the_server_takes_the_answer() {
        let (server, o) = vesper_login::ServerLogin::start(&hash(), "srv-1").unwrap();
        let offer = AdminLoginOffer {
            login_id: "l1".into(),
            salt: o.hashing.salt,
            memory_kib: o.hashing.memory_kib,
            passes: o.hashing.passes,
            lanes: o.hashing.lanes,
            message: hex(&o.message),
        };
        let a = answer("correct horse", "srv-1", offer.clone()).unwrap();
        let ok = server
            .finish(&unhex(&a.message).unwrap(), &unhex(&a.proof).unwrap())
            .unwrap();
        assert_eq!((hex(&ok.proof), ok.token), (a.server_proof, a.token));
        let bad = AdminLoginOffer {
            message: "zz".into(),
            ..offer
        };
        assert!(answer("correct horse", "srv-1", bad).is_err());
    }
}
