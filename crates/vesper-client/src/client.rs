//! A typed REST client for a Vesper server's `/api/v1`, over the protocol types: the bearer
//! key it was paired with, and the session's token (`X-Vesper-Session`) where one was given.

use crate::ClientError;
use crate::http;
use serde::Serialize;
use serde::de::DeserializeOwned;
use std::time::Duration;

/// How long a request may take by default.
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(10);

/// A Vesper server as `GET /api/v1/server` names it (the fields a client needs, read
/// leniently: any server that answers that route).
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ServerIdentity {
    /// Its id (`ServerInfo.id`).
    pub id: String,
    /// Its name.
    pub name: String,
    /// Its version.
    pub version: String,
    /// The site it is in (`ServerInfo.siteId`).
    pub site_id: Option<String>,
    /// Something is on at it now: a service, a recording, … (`ServerInfo.inUse`).
    pub in_use: bool,
}

/// A client of one Vesper server.
#[derive(Clone, Debug)]
pub struct Client {
    base: String,
    key: Option<String>,
    session: Option<String>,
    timeout: Duration,
}

impl Client {
    /// For the server at `base` (`http://host:port`), without a key.
    pub fn new(base: impl Into<String>) -> Self {
        Client {
            base: base.into().trim_end_matches('/').to_string(),
            key: None,
            session: None,
            timeout: DEFAULT_TIMEOUT,
        }
    }

    /// With the bearer key (`idn1.…`).
    pub fn with_key(mut self, key: impl Into<String>) -> Self {
        self.key = Some(key.into());
        self
    }

    /// With a session's token (`SiteSession.session`), sent as `X-Vesper-Session`.
    pub fn with_session(mut self, session: Option<String>) -> Self {
        self.session = session;
        self
    }

    /// With another time limit per request (per read, for a download).
    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    /// The server's address.
    pub fn base_url(&self) -> &str {
        &self.base
    }

    /// The full URL of `path` under `/api/v1`.
    pub fn url(&self, path: &str) -> String {
        format!("{}/api/v1{path}", self.base)
    }

    /// The key's and the session's headers.
    pub fn auth_headers(&self) -> Vec<(&'static str, String)> {
        let mut h = Vec::new();
        if let Some(k) = &self.key {
            h.push(("Authorization", format!("Bearer {k}")));
        }
        if let Some(s) = &self.session {
            h.push(("X-Vesper-Session", s.clone()));
        }
        h
    }

    /// `method path` (under `/api/v1`) with a JSON `body`: the answer, whatever its status.
    pub fn send(
        &self,
        method: &str,
        path: &str,
        body: Option<&[u8]>,
    ) -> Result<http::Response, ClientError> {
        let auth = self.auth_headers();
        let mut headers: Vec<(&str, &str)> = auth.iter().map(|(k, v)| (*k, v.as_str())).collect();
        if body.is_some() {
            headers.push(("Content-Type", "application/json"));
        }
        http::request(method, &self.url(path), &headers, body, self.timeout)
            .map_err(|e| ClientError::Unreachable(format!("{}: {e}", self.base)))
    }

    /// [`Client::send`], a `2xx` answer's body; any other answer is an error.
    pub fn call(
        &self,
        method: &str,
        path: &str,
        body: Option<&[u8]>,
    ) -> Result<Vec<u8>, ClientError> {
        let r = self.send(method, path, body)?;
        if (200..300).contains(&r.status) {
            Ok(r.body)
        } else {
            Err(ClientError::from_answer(r.status, &r.body))
        }
    }

    /// `method path` with `body` as JSON (none: no body): its answer as `T`.
    pub fn json<B: Serialize + ?Sized, T: DeserializeOwned>(
        &self,
        method: &str,
        path: &str,
        body: Option<&B>,
    ) -> Result<T, ClientError> {
        let b = body
            .map(serde_json::to_vec)
            .transpose()
            .map_err(|e| ClientError::Unexpected(e.to_string()))?;
        let answer = self.call(method, path, b.as_deref())?;
        serde_json::from_slice(&answer).map_err(|e| ClientError::Unexpected(e.to_string()))
    }

    /// Uploads the file at `file` to `path` (under `/api/v1`) as the request's body (see
    /// [`http::upload_file`]; `progress` hears (sent, size) and stops it with `false`): a `2xx`
    /// answer's body as `T`, any other answer an error.
    pub fn upload<T: DeserializeOwned>(
        &self,
        path: &str,
        file: &std::path::Path,
        progress: &mut dyn FnMut(u64, u64) -> bool,
    ) -> Result<T, ClientError> {
        let auth = self.auth_headers();
        let headers: Vec<(&str, &str)> = auth.iter().map(|(k, v)| (*k, v.as_str())).collect();
        let r = http::upload_file(&self.url(path), &headers, file, self.timeout, progress)
            .map_err(|e| ClientError::Unreachable(format!("{}: {e}", self.base)))?;
        if !(200..300).contains(&r.status) {
            return Err(ClientError::from_answer(r.status, &r.body));
        }
        serde_json::from_slice(&r.body).map_err(|e| ClientError::Unexpected(e.to_string()))
    }

    /// `POST /codex/package-imports`: uploads a Vesper package (checked there: its preview).
    pub fn upload_package(
        &self,
        file: &std::path::Path,
        progress: &mut dyn FnMut(u64, u64) -> bool,
    ) -> Result<protocol::PackagePreview, ClientError> {
        self.upload("/codex/package-imports", file, progress)
    }

    /// `POST /codex/media/have`: which of these media files the Codex's library has.
    pub fn media_have(&self, sha256s: Vec<String>) -> Result<protocol::MediaHad, ClientError> {
        self.post("/codex/media/have", &protocol::MediaHave { sha256s })
    }

    /// `GET path` as `T`.
    pub fn get<T: DeserializeOwned>(&self, path: &str) -> Result<T, ClientError> {
        self.json::<(), T>("GET", path, None)
    }

    /// `POST path` with `body`, as `T`.
    pub fn post<B: Serialize + ?Sized, T: DeserializeOwned>(
        &self,
        path: &str,
        body: &B,
    ) -> Result<T, ClientError> {
        self.json("POST", path, Some(body))
    }

    /// `PUT path` with `body`, as `T`.
    pub fn put<B: Serialize + ?Sized, T: DeserializeOwned>(
        &self,
        path: &str,
        body: &B,
    ) -> Result<T, ClientError> {
        self.json("PUT", path, Some(body))
    }

    /// `method path` with `body` as JSON, its answer's body not read (`204`).
    pub fn act<B: Serialize + ?Sized>(
        &self,
        method: &str,
        path: &str,
        body: Option<&B>,
    ) -> Result<(), ClientError> {
        let b = body
            .map(serde_json::to_vec)
            .transpose()
            .map_err(|e| ClientError::Unexpected(e.to_string()))?;
        self.call(method, path, b.as_deref()).map(|_| ())
    }

    /// Downloads `path` (under `/api/v1`) into `part`, carrying on from where an earlier try
    /// stopped ([`http::download_resume`]), with the key.
    pub fn download_resume(
        &self,
        path: &str,
        part: &std::path::Path,
        progress: &mut dyn FnMut(u64, Option<u64>) -> bool,
    ) -> anyhow::Result<u64> {
        let auth = self.auth_headers();
        let headers: Vec<(&str, &str)> = auth.iter().map(|(k, v)| (*k, v.as_str())).collect();
        http::download_resume(&self.url(path), &headers, part, self.timeout, progress)
    }

    // ---- the routes ---------------------------------------------------------------------

    /// `GET /server`: what the server is (unpaired too).
    pub fn server(&self) -> Result<ServerIdentity, ClientError> {
        self.get("/server")
    }

    /// `GET /site`: the site as this server runs it.
    pub fn site(&self) -> Result<protocol::SiteStatus, ClientError> {
        self.get("/site")
    }

    /// `PUT /site/name`: names the site (the server machine may, while it was never named).
    pub fn name_site(&self, name: &str) -> Result<protocol::SiteName, ClientError> {
        self.put("/site/name", &protocol::SiteName { name: name.into() })
    }

    /// `GET /site/pairing-code`: the rolling pairing code and the role it gives.
    pub fn pairing_code(&self) -> Result<protocol::SitePairingCode, ClientError> {
        self.get("/site/pairing-code")
    }

    /// `PUT /site/admin-password`: chooses the admin password; without `current` the reset,
    /// which the server takes only from its own machine.
    pub fn set_admin_password(&self, p: &protocol::SetAdminPassword) -> Result<(), ClientError> {
        self.act("PUT", "/site/admin-password", Some(p))
    }

    /// `PUT /updates/launchers/{machineId}`: a Launcher's report; the actions queued for it,
    /// and how the server checks GitHub for the releases it fills its channel with.
    pub fn report(
        &self,
        r: &protocol::LauncherReport,
    ) -> Result<protocol::LauncherActions, ClientError> {
        self.put(&format!("/updates/launchers/{}", r.machine_id), r)
    }

    /// `GET /updates/packages`: the site's update channel.
    pub fn packages(&self) -> Result<Vec<protocol::UpdatePackage>, ClientError> {
        self.get("/updates/packages")
    }

    /// `GET /updates/packages/{id}/signature`: a package's `.minisig`.
    pub fn package_signature(&self, id: &str) -> Result<String, ClientError> {
        let b = self.call("GET", &format!("/updates/packages/{id}/signature"), None)?;
        String::from_utf8(b).map_err(|e| ClientError::Unexpected(e.to_string()))
    }

    /// `POST /updates/launchers/{machineId}/join-code`: a join code for the machine's display
    /// box (its Launcher key).
    pub fn join_code(&self, machine: &str) -> Result<protocol::LauncherJoinCode, ClientError> {
        self.post(
            &format!("/updates/launchers/{machine}/join-code"),
            &serde_json::json!({}),
        )
    }

    /// `GET /updates/launchers/{machineId}/pictures`: what the site's server sends on the
    /// network that the machine can show as a webcam (its Launcher key).
    pub fn camera_pictures(&self, machine: &str) -> Result<protocol::CameraPictures, ClientError> {
        self.get(&format!("/updates/launchers/{machine}/pictures"))
    }

    /// `DELETE /updates/launchers/{machineId}`: the machine leaves the site (its PC row and
    /// every key of it go; its Launcher key).
    pub fn leave_site(&self, machine: &str) -> Result<(), ClientError> {
        self.act::<()>("DELETE", &format!("/updates/launchers/{machine}"), None)
    }

    /// `POST /updates/launchers/{machineId}/app-key/{app}`: the PC's key for `app`, made or
    /// re-issued (the one before is revoked; its Launcher key).
    pub fn app_key(
        &self,
        machine: &str,
        app: protocol::PcApp,
    ) -> Result<protocol::PairedKey, ClientError> {
        self.post(
            &format!("/updates/launchers/{machine}/app-key/{app}"),
            &serde_json::json!({}),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_carry_the_key_and_the_session() {
        let c = Client::new("http://192.0.2.10:5555/")
            .with_key("idn1.k")
            .with_session(Some("s-1".into()));
        assert_eq!(c.base_url(), "http://192.0.2.10:5555");
        assert_eq!(c.url("/server"), "http://192.0.2.10:5555/api/v1/server");
        assert_eq!(
            c.auth_headers(),
            [
                ("Authorization", "Bearer idn1.k".to_string()),
                ("X-Vesper-Session", "s-1".to_string())
            ]
        );
        assert!(Client::new("http://x").auth_headers().is_empty());
    }

    #[test]
    fn an_address_that_isnt_http_is_unreachable() {
        let e = Client::new("https://192.0.2.10").server().unwrap_err();
        assert!(matches!(e, ClientError::Unreachable(_)), "{e}");
    }
}
