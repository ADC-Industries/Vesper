//! Pairing with a site's server (`POST /api/v1/pair`): with a pairing code the key comes back
//! at once; without one (or at a relay with a code the site's server found wrong) the pairing
//! waits for an admin's approval, and the client asks `GET /api/v1/pair/{pairingId}` until it
//! has an answer ([`wait`]). Answers are put in words for people ([`PairAnswer::No`]).

use crate::Client;
use protocol::{PairPending, PairRequest, PairResponse};
use std::time::{Duration, Instant};

/// The site's server's answer to a pairing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PairAnswer {
    /// Paired: the key (and, for a Launcher, the PC's app keys).
    Paired(PairResponse),
    /// Waiting for an admin's approval. Its check code is kept only when it is 6 digits.
    Waiting(PairPending),
    /// Refused, ended, or the server can't be reached: why, for people.
    No(String),
}

/// The answer `status` with `body` to `POST /pair` or `GET /pair/{id}`.
pub fn answer(status: u16, body: &[u8]) -> PairAnswer {
    let unexpected = || PairAnswer::No("the site's server answered something unexpected".into());
    match status {
        200 => match serde_json::from_slice::<PairResponse>(body) {
            Ok(r) => PairAnswer::Paired(r),
            Err(_) => unexpected(),
        },
        202 => match serde_json::from_slice::<PairPending>(body) {
            Ok(mut p) => {
                p.check_code = p
                    .check_code
                    .filter(|c| c.len() == 6 && c.bytes().all(|b| b.is_ascii_digit()));
                PairAnswer::Waiting(p)
            }
            Err(_) => unexpected(),
        },
        _ => {
            let e = crate::ClientError::from_answer(status, body);
            let message = e.message();
            PairAnswer::No(match status {
                401 => "that code isn't right (or it changed meanwhile): type the code the site's server shows now".into(),
                403 => format!("refused: {message}"),
                404 => "the request ended without an answer (after 10 minutes): pair again".into(),
                429 => message.trim().to_string(),
                _ => format!("the site's server answered {status}: {message}"),
            })
        }
    }
}

/// `POST /pair`.
pub fn pair(c: &Client, req: &PairRequest) -> PairAnswer {
    let body = match serde_json::to_vec(req) {
        Ok(b) => b,
        Err(e) => return PairAnswer::No(e.to_string()),
    };
    match c.send("POST", "/pair", Some(&body)) {
        Ok(r) => answer(r.status, &r.body),
        Err(e) => PairAnswer::No(format!(
            "the site's server can't be reached: {}",
            e.message()
        )),
    }
}

/// `GET /pair/{pairingId}`: the waiting pairing's answer. `None`: the server can't be reached
/// now (ask again).
pub fn status(c: &Client, pairing_id: &str) -> Option<PairAnswer> {
    c.send("GET", &format!("/pair/{pairing_id}"), None)
        .ok()
        .map(|r| answer(r.status, &r.body))
}

/// `DELETE /pair/{pairingId}`: takes the waiting pairing back (best effort).
pub fn withdraw(c: &Client, pairing_id: &str) {
    let _ = c.send("DELETE", &format!("/pair/{pairing_id}"), None);
}

/// Asks for the waiting pairing's answer every `every` until there is one, or until `until`
/// (then it is taken back). `keep_going` hears each waiting answer and stops the wait by
/// answering `false` (the pairing is taken back).
pub fn wait(
    c: &Client,
    pending: &PairPending,
    every: Duration,
    until: Instant,
    keep_going: &mut dyn FnMut(&PairPending) -> bool,
) -> PairAnswer {
    let id = pending.pairing_id.clone();
    let mut last = pending.clone();
    loop {
        if !keep_going(&last) {
            withdraw(c, &id);
            return PairAnswer::No("stopped waiting for an approval".into());
        }
        if Instant::now() >= until {
            withdraw(c, &id);
            return PairAnswer::No("no answer came from the site's server in time".into());
        }
        std::thread::sleep(every);
        match status(c, &id) {
            Some(PairAnswer::Waiting(p)) => last = p,
            Some(a) => return a,
            None => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_waiting_answer_carries_its_check_code() {
        let code = |body: &str| match answer(202, body.as_bytes()) {
            PairAnswer::Waiting(p) => {
                assert_eq!((p.pairing_id.as_str(), p.expires_in_seconds), ("s1", 540));
                p.check_code
            }
            a => panic!("waiting: {a:?}"),
        };
        let base = r#""pairingId":"s1","expiresInSeconds":540"#;
        assert_eq!(
            code(&format!(r#"{{{base},"checkCode":"305718"}}"#)).as_deref(),
            Some("305718")
        );
        assert_eq!(code(&format!("{{{base}}}")), None);
        // Anything but six digits isn't shown.
        assert_eq!(code(&format!(r#"{{{base},"checkCode":"<b>x</b>"}}"#)), None);
    }

    #[test]
    fn refusals_are_put_in_words() {
        let no = |s, b: &str| match answer(s, b.as_bytes()) {
            PairAnswer::No(m) => m,
            a => panic!("{a:?}"),
        };
        assert!(no(401, "{}").contains("code isn't right"));
        assert_eq!(
            no(
                403,
                r#"{"error":{"code":"forbidden","message":"denied by an admin"}}"#
            ),
            "refused: denied by an admin"
        );
        assert!(no(404, "").contains("ended without an answer"));
        assert_eq!(
            no(
                429,
                r#"{"error":{"code":"tooMany","message":"too many tries "}}"#
            ),
            "too many tries"
        );
        assert!(no(503, r#"{"error":{"message":"no site"}}"#).contains("503: no site"));
        assert!(no(200, "{}").contains("unexpected"));
    }

    #[test]
    fn a_launchers_pairing_carries_the_app_keys() {
        let a = answer(
            200,
            br#"{"token":"t","clientId":"k","pcId":"m-1","role":"admin","appKeys":[{"app":"oriel","key":{"token":"o","keyId":"ko"}},{"app":"transept","key":{"token":"t2","keyId":"kt"}}]}"#,
        );
        let PairAnswer::Paired(r) = a else {
            panic!("{a:?}")
        };
        assert_eq!(r.pc_id.as_deref(), Some("m-1"));
        assert_eq!(r.role, Some(protocol::PcRole::Admin));
        let ids: Vec<(protocol::PcApp, &str)> = r
            .app_keys
            .iter()
            .map(|k| (k.app, k.key.key_id.as_str()))
            .collect();
        assert_eq!(
            ids,
            [
                (protocol::PcApp::Oriel, "ko"),
                (protocol::PcApp::Transept, "kt")
            ]
        );
    }
}
