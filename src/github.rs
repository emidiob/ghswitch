//! Client dell'API GitHub (solo `github.com`; l'URL di base si cambia con `GHSWITCH_API_URL` nei test).
//!
//! Il token compare solo nell'header `Authorization`: non finisce mai in un messaggio d'errore.

use crate::lang::tr;
use anyhow::{Context, Result, anyhow, bail};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::time::Duration;
use ureq::http::{Response, header};

const DEFAULT_BASE: &str = "https://api.github.com";
const TIMEOUT: Duration = Duration::from_secs(30);
/// Tetto di sicurezza alle pagine seguite (100 elementi l'una).
const MAX_PAGES: usize = 200;

/// Provider crittografico `ring`. rustls lo marca deprecato (niente algoritmi post-quantum), ma è
/// l'unico che si compila senza toolchain C/cmake (aws-lc) anche su Windows; qui parliamo solo con GitHub.
#[allow(deprecated)]
fn ring_provider() -> rustls::crypto::CryptoProvider {
    rustls::crypto::ring::default_provider()
}

/// Un repository come lo restituisce `GET /user/repos`.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct RepoInfo {
    pub full_name: String,
    pub private: bool,
    #[serde(default)]
    pub updated_at: String,
    pub clone_url: String,
    #[serde(default)]
    pub archived: bool,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub permissions: Permissions,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
pub struct Permissions {
    #[serde(default)]
    pub admin: bool,
}

/// Chi può lavorare su un repo.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
pub struct Person {
    pub login: String,
    /// `read`, `triage`, `write`, `maintain`, `admin`, o un ruolo dell'organizzazione.
    #[serde(default)]
    pub role_name: String,
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
pub struct Invite {
    pub id: u64,
    /// `None` se l'invito è a un'email.
    pub invitee: Option<Person>,
}

/// Client con il token di un account (vuoto = senza account). Non implementa `Debug`, così il token non finisce nei log.
pub struct GitHub {
    base: String,
    token: String,
    agent: ureq::Agent,
}

#[derive(Deserialize)]
struct UserBody {
    login: String,
    id: Option<u64>,
}

#[derive(Deserialize)]
struct OrgBody {
    login: String,
}

impl GitHub {
    /// `https://api.github.com`; nei test (build di debug) l'indirizzo in `GHSWITCH_API_URL`.
    pub fn new(token: &str) -> Self {
        let base = match std::env::var("GHSWITCH_API_URL") {
            Ok(v) if cfg!(debug_assertions) && !v.trim().is_empty() => v,
            _ => DEFAULT_BASE.to_string(),
        };
        Self::with_base(&base, token)
    }

    /// Per ciò che è pubblico: senza token.
    pub fn anonymous() -> Self {
        Self::new("")
    }

    pub fn with_base(base: &str, token: &str) -> Self {
        let tls = ureq::tls::TlsConfig::builder()
            .unversioned_rustls_crypto_provider(Arc::new(ring_provider()))
            .build();
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .tls_config(tls)
            .http_status_as_error(false)
            .timeout_global(Some(TIMEOUT))
            .build()
            .into();
        Self {
            base: base.trim_end_matches('/').to_string(),
            token: token.to_string(),
            agent,
        }
    }

    fn url(&self, path: &str) -> String {
        format!("{}{path}", self.base)
    }

    fn get(&self, url: &str) -> Result<Response<ureq::Body>> {
        self.get_as(url, "application/vnd.github+json")
    }

    fn get_as(&self, url: &str, accept: &str) -> Result<Response<ureq::Body>> {
        let mut req = self.agent.get(url);
        if !self.token.is_empty() {
            req = req.header("Authorization", format!("Bearer {}", self.token));
        }
        req.header("User-Agent", "ghswitch")
            .header("Accept", accept)
            .call()
            .map_err(|e| unreachable_error(&e))
    }

    /// L'email privata che GitHub dà a ogni utente: collega i commit al profilo senza mostrare quella vera.
    pub fn noreply_email(&self) -> Result<Option<String>> {
        let mut resp = ok_or_error(self.get(&self.url("/user"))?)?;
        let body: UserBody = resp.body_mut().read_json().map_err(|_| bad_body())?;
        Ok(body
            .id
            .map(|id| format!("{id}+{}@users.noreply.github.com", body.login)))
    }

    /// Login e scope del token (`X-OAuth-Scopes`; vuoti per i token fine-grained, che non li espongono).
    pub fn user(&self) -> Result<(String, Vec<String>)> {
        let mut resp = ok_or_error(self.get(&self.url("/user"))?)?;
        let scopes = resp
            .headers()
            .get("x-oauth-scopes")
            .and_then(|v| v.to_str().ok())
            .map(|v| {
                v.split(',')
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .collect()
            })
            .unwrap_or_default();
        let body: UserBody = resp.body_mut().read_json().map_err(|_| bad_body())?;
        Ok((body.login, scopes))
    }

    pub fn orgs(&self) -> Result<Vec<String>> {
        let orgs: Vec<OrgBody> = self.get_pages("/user/orgs?per_page=100")?;
        Ok(orgs.into_iter().map(|o| o.login).collect())
    }

    pub fn repos(&self) -> Result<Vec<RepoInfo>> {
        self.get_pages("/user/repos?per_page=100")
    }

    /// Gli ultimi commit del ramo principale, dal più recente. Vuoto per un repo senza commit.
    pub fn recent_commits(&self, owner: &str, repo: &str) -> Result<Vec<String>> {
        #[derive(Deserialize)]
        struct Commit {
            sha: String,
        }
        let path = format!("/repos/{}/{}/commits?per_page=100", enc(owner), enc(repo));
        let resp = self.get(&self.url(&path))?;
        if resp.status().as_u16() == 409 {
            return Ok(Vec::new());
        }
        let list: Vec<Commit> = ok_or_error(resp)?
            .body_mut()
            .read_json()
            .map_err(|_| bad_body())?;
        Ok(list.into_iter().map(|c| c.sha).collect())
    }

    /// GitHub nasconde i risultati di qualche organizzazione finché il token non è autorizzato (SSO):
    /// risponde 200 ma con `X-GitHub-SSO: partial-results`.
    pub fn sso_hides_results(&self) -> Result<bool> {
        let resp = ok_or_error(self.get(&self.url("/user/repos?per_page=1"))?)?;
        Ok(resp
            .headers()
            .get("x-github-sso")
            .and_then(|v| v.to_str().ok())
            .is_some_and(|v| v.trim_start().starts_with("partial-results")))
    }

    /// `Ok(false)` solo per un 404: il repo non esiste (o il token non lo vede).
    pub fn repo_exists(&self, owner: &str, repo: &str) -> Result<bool> {
        Ok(self.repo_full_name(owner, repo)?.is_some())
    }

    /// `Ok(None)` per un 404 (il repo non esiste o il token non lo vede); altrimenti il `full_name`
    /// come lo scrive GitHub (maiuscole comprese), o `owner/repo` com'è stato chiesto se la risposta non lo contiene.
    pub fn repo_full_name(&self, owner: &str, repo: &str) -> Result<Option<String>> {
        let resp = self.get(&self.url(&format!("/repos/{}/{}", enc(owner), enc(repo))))?;
        if resp.status().as_u16() == 404 {
            return Ok(None);
        }
        let mut resp = ok_or_error(resp)?;
        let full = resp
            .body_mut()
            .read_json::<serde_json::Value>()
            .ok()
            .and_then(|v| v.get("full_name")?.as_str().map(str::to_string))
            .filter(|n| {
                n.split_once('/')
                    .is_some_and(|(o, r)| !o.is_empty() && !r.is_empty())
            });
        Ok(Some(full.unwrap_or_else(|| format!("{owner}/{repo}"))))
    }

    /// Il token può caricare in `owner/repo`? `None` per un 404 (il repo non esiste o non lo vede).
    pub fn can_push(&self, owner: &str, repo: &str) -> Result<Option<bool>> {
        let resp = self.get(&self.url(&format!("/repos/{}/{}", enc(owner), enc(repo))))?;
        if resp.status().as_u16() == 404 {
            return Ok(None);
        }
        let body: serde_json::Value = ok_or_error(resp)?
            .body_mut()
            .read_json()
            .map_err(|_| bad_body())?;
        Ok(Some(body["permissions"]["push"].as_bool().unwrap_or(false)))
    }

    /// Crea `owner/repo`: sotto l'utente (`POST /user/repos`) o sotto un'organizzazione.
    pub fn create_repo(
        &self,
        owner: &str,
        repo: &str,
        private: bool,
        owner_is_user: bool,
    ) -> Result<RepoInfo> {
        let path = if owner_is_user {
            "/user/repos".to_string()
        } else {
            format!("/orgs/{}/repos", enc(owner))
        };
        let resp = self
            .agent
            .post(self.url(&path))
            .header("Authorization", format!("Bearer {}", self.token))
            .header("User-Agent", "ghswitch")
            .header("Accept", "application/vnd.github+json")
            .send_json(serde_json::json!({ "name": repo, "private": private }))
            .map_err(|e| unreachable_error(&e))?;
        let mut resp = ok_or_error(resp)?;
        resp.body_mut().read_json().map_err(|_| bad_body())
    }

    /// Cambia nome a `owner/repo`. GitHub continua a rispondere anche al nome vecchio.
    pub fn rename_repo(&self, owner: &str, repo: &str, new: &str) -> Result<RepoInfo> {
        let resp = self
            .agent
            .patch(self.url(&format!("/repos/{}/{}", enc(owner), enc(repo))))
            .header("Authorization", format!("Bearer {}", self.token))
            .header("User-Agent", "ghswitch")
            .header("Accept", "application/vnd.github+json")
            .send_json(serde_json::json!({ "name": new }))
            .map_err(|e| unreachable_error(&e))?;
        let mut resp = ok_or_error(resp)?;
        resp.body_mut().read_json().map_err(|_| bad_body())
    }

    pub fn repo(&self, owner: &str, repo: &str) -> Result<RepoInfo> {
        let mut resp = ok_or_error(self.get(&self.repo_url(owner, repo, ""))?)?;
        resp.body_mut().read_json().map_err(|_| bad_body())
    }

    fn repo_url(&self, owner: &str, repo: &str, rest: &str) -> String {
        self.url(&format!("/repos/{}/{}{rest}", enc(owner), enc(repo)))
    }

    pub fn edit_repo(&self, owner: &str, repo: &str, edit: &impl Serialize) -> Result<()> {
        let req = self.agent.patch(self.repo_url(owner, repo, ""));
        let resp = self
            .signed(req)
            .send_json(edit)
            .map_err(|e| unreachable_error(&e))?;
        ok_or_error(resp).map(|_| ())
    }

    fn signed<B>(&self, req: ureq::RequestBuilder<B>) -> ureq::RequestBuilder<B> {
        req.header("Authorization", format!("Bearer {}", self.token))
            .header("User-Agent", "ghswitch")
            .header("Accept", "application/vnd.github+json")
    }

    fn delete(&self, url: String) -> Result<()> {
        let resp = self
            .signed(self.agent.delete(url))
            .call()
            .map_err(|e| unreachable_error(&e))?;
        ok_or_error(resp).map(|_| ())
    }

    pub fn delete_repo(&self, owner: &str, repo: &str) -> Result<()> {
        self.delete(self.repo_url(owner, repo, ""))
    }

    pub fn people(&self, owner: &str, repo: &str) -> Result<Vec<Person>> {
        self.get_pages(&format!(
            "/repos/{}/{}/collaborators?per_page=100",
            enc(owner),
            enc(repo)
        ))
    }

    pub fn invites(&self, owner: &str, repo: &str) -> Result<Vec<Invite>> {
        self.get_pages(&format!(
            "/repos/{}/{}/invitations?per_page=100",
            enc(owner),
            enc(repo)
        ))
    }

    pub fn user_exists(&self, login: &str) -> Result<bool> {
        let resp = self.get(&self.url(&format!("/users/{}", enc(login))))?;
        if resp.status().as_u16() == 404 {
            return Ok(false);
        }
        ok_or_error(resp).map(|_| true)
    }

    /// `Ok(false)` se la persona poteva già lavorarci (204): non parte nessun invito.
    pub fn invite(&self, owner: &str, repo: &str, login: &str, can: &str) -> Result<bool> {
        let url = self.repo_url(owner, repo, &format!("/collaborators/{}", enc(login)));
        let resp = self
            .signed(self.agent.put(url))
            .send_json(serde_json::json!({ "permission": can }))
            .map_err(|e| unreachable_error(&e))?;
        Ok(ok_or_error(resp)?.status().as_u16() != 204)
    }

    pub fn remove_person(&self, owner: &str, repo: &str, login: &str) -> Result<()> {
        self.delete(self.repo_url(owner, repo, &format!("/collaborators/{}", enc(login))))
    }

    pub fn cancel_invite(&self, owner: &str, repo: &str, id: u64) -> Result<()> {
        self.delete(self.repo_url(owner, repo, &format!("/invitations/{id}")))
    }

    /// Pagina e versione (da `Cargo.toml`) del repo pubblico numero `id`, che resta lo stesso anche se
    /// il repo cambia nome. `None` se non è pubblico.
    pub fn published_version(&self, id: &str) -> Result<Option<(String, String)>> {
        let base = self.url(&format!("/repositories/{}", enc(id)));
        let resp = self.get(&base)?;
        if resp.status().as_u16() == 404 {
            return Ok(None);
        }
        let about: serde_json::Value = ok_or_error(resp)?
            .body_mut()
            .read_json()
            .map_err(|_| bad_body())?;
        let resp = self.get_as(
            &format!("{base}/contents/Cargo.toml"),
            "application/vnd.github.raw+json",
        )?;
        let text = ok_or_error(resp)?
            .body_mut()
            .read_to_string()
            .map_err(|_| bad_body())?;
        let version = toml::from_str::<toml::Value>(&text)
            .ok()
            .and_then(|t| Some(t.get("package")?.get("version")?.as_str()?.to_string()));
        Ok(about["html_url"].as_str().map(String::from).zip(version))
    }

    /// Scarica tutte le pagine di una lista, seguendo `Link: <…>; rel="next"`.
    /// Il token viene mandato solo a indirizzi che iniziano con l'URL di base.
    fn get_pages<T: serde::de::DeserializeOwned>(&self, first: &str) -> Result<Vec<T>> {
        let mut out = Vec::new();
        let mut url = self.url(first);
        for _ in 0..MAX_PAGES {
            let mut resp = ok_or_error(self.get(&url)?)?;
            let next = resp
                .headers()
                .get(header::LINK)
                .and_then(|v| v.to_str().ok())
                .and_then(next_link);
            let page: Vec<T> = resp.body_mut().read_json().map_err(|_| bad_body())?;
            out.extend(page);
            match next {
                Some(n) if is_under(&self.base, &n) => url = n,
                Some(_) => bail!(
                    "{}",
                    tr!(
                        "GitHub ha indicato una pagina successiva su un altro indirizzo: mi fermo."
                    )
                ),
                None => return Ok(out),
            }
        }
        bail!("{}", tr!("Troppe pagine di risultati da GitHub: mi fermo."))
    }
}

/// `url` sta sotto `base`: uguale, oppure `base` seguito da `/` o `?` (non basta il prefisso:
/// `https://api.github.com.evil.example` inizia con `https://api.github.com`).
fn is_under(base: &str, url: &str) -> bool {
    url.strip_prefix(base)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with(['/', '?']))
}

/// L'URL con `rel="next"` in un header `Link`.
fn next_link(value: &str) -> Option<String> {
    value.split(',').find_map(|part| {
        let (url, params) = part.split_once(';')?;
        let is_next = params
            .split(';')
            .any(|p| p.trim().replace(' ', "") == "rel=\"next\"");
        let url = url.trim().strip_prefix('<')?.strip_suffix('>')?;
        is_next.then(|| url.to_string())
    })
}

/// Codifica per un segmento di percorso: tiene solo `A-Za-z0-9-._~`.
fn enc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn unreachable_error(e: &ureq::Error) -> anyhow::Error {
    // Gli errori di ureq non contengono gli header, quindi nemmeno il token.
    anyhow!("{}", tr!("Non riesco a contattare GitHub: {e}"))
}

fn bad_body() -> anyhow::Error {
    anyhow!("{}", tr!("GitHub ha risposto con un formato inatteso."))
}

/// Lascia passare le risposte 2xx; per le altre costruisce l'errore in italiano.
fn ok_or_error(resp: Response<ureq::Body>) -> Result<Response<ureq::Body>> {
    let status = resp.status().as_u16();
    if (200..300).contains(&status) {
        return Ok(resp);
    }
    let sso = resp.headers().contains_key("x-github-sso");
    Err(match status {
        401 => anyhow!("{}", tr!("token non valido o scaduto")),
        403 if sso => anyhow!("{}", tr!(
            "autorizza il token per l'organizzazione (SSO): su GitHub apri Settings → Developer settings → \
             Personal access tokens e usa «Configure SSO»"
        )),
        403 => anyhow!("{}", tr!("GitHub ha rifiutato la richiesta (403): il token non ha i permessi necessari o il limite di richieste è esaurito")),
        404 => anyhow!("{}", tr!("GitHub non ha trovato la risorsa richiesta (404)")),
        422 => anyhow!("{}", tr!("GitHub non ha accettato la richiesta (422): il piano o le regole del proprietario non lo permettono")),
        s => anyhow!("{}", tr!("GitHub ha risposto con un errore (HTTP {s})")),
    })
    .with_context(|| tr!("richiesta a GitHub non riuscita"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use httpmock::prelude::*;

    const TOKEN: &str = "ghp_SEGRETISSIMO";

    fn client(server: &MockServer) -> GitHub {
        GitHub::with_base(&server.base_url(), TOKEN)
    }

    fn repo_json(name: &str) -> serde_json::Value {
        serde_json::json!({
            "full_name": name, "private": true, "updated_at": "2026-01-02T03:04:05Z",
            "clone_url": format!("https://github.com/{name}.git"), "id": 1
        })
    }

    #[test]
    fn user_returns_login_and_scopes_and_sends_headers() {
        let server = MockServer::start();
        let m = server.mock(|when, then| {
            when.method(GET)
                .path("/user")
                .header("authorization", format!("Bearer {TOKEN}"))
                .header("user-agent", "ghswitch")
                .header("accept", "application/vnd.github+json");
            then.status(200)
                .header("X-OAuth-Scopes", "repo, read:org")
                .json_body(serde_json::json!({"login": "devstudio"}));
        });
        let (login, scopes) = client(&server).user().unwrap();
        m.assert();
        assert_eq!(login, "devstudio");
        assert_eq!(scopes, vec!["repo", "read:org"]);
    }

    #[test]
    fn user_without_scopes_header_has_no_scopes() {
        let server = MockServer::start();
        server.mock(|when, then| {
            when.method(GET).path("/user");
            then.status(200)
                .json_body(serde_json::json!({"login": "x"}));
        });
        assert!(client(&server).user().unwrap().1.is_empty());
    }

    #[test]
    fn status_401_is_invalid_token_and_never_leaks_it() {
        let server = MockServer::start();
        server.mock(|when, then| {
            when.method(GET).path("/user");
            then.status(401)
                .json_body(serde_json::json!({"message": "Bad credentials"}));
        });
        let e = format!("{:#}", client(&server).user().err().unwrap());
        assert!(e.contains("token non valido o scaduto"), "{e}");
        assert!(!e.contains(TOKEN), "{e}");
    }

    #[test]
    fn status_403_with_sso_header_asks_to_authorize_the_token() {
        let server = MockServer::start();
        server.mock(|when, then| {
            when.method(GET).path("/user/orgs");
            then.status(403).header(
                "X-GitHub-SSO",
                "required; url=https://github.com/orgs/x/sso",
            );
        });
        let e = format!("{:#}", client(&server).orgs().err().unwrap());
        assert!(
            e.contains("autorizza il token per l'organizzazione (SSO)"),
            "{e}"
        );
        assert!(!e.contains(TOKEN));
    }

    #[test]
    fn status_403_without_sso_is_a_plain_refusal() {
        let server = MockServer::start();
        server.mock(|when, then| {
            when.method(GET).path("/user");
            then.status(403);
        });
        let e = format!("{:#}", client(&server).user().err().unwrap());
        assert!(e.contains("403") && !e.contains("SSO"), "{e}");
    }

    #[test]
    fn unreachable_server_error_does_not_leak_the_token() {
        let e = format!(
            "{:#}",
            GitHub::with_base("http://127.0.0.1:1", TOKEN)
                .user()
                .err()
                .unwrap()
        );
        assert!(e.contains("Non riesco a contattare GitHub"), "{e}");
        assert!(!e.contains(TOKEN), "{e}");
    }

    #[test]
    fn orgs_lists_logins() {
        let server = MockServer::start();
        server.mock(|when, then| {
            when.method(GET)
                .path("/user/orgs")
                .query_param("per_page", "100");
            then.status(200)
                .json_body(serde_json::json!([{"login": "studio-org"}, {"login": "altra"}]));
        });
        assert_eq!(client(&server).orgs().unwrap(), vec!["studio-org", "altra"]);
    }

    #[test]
    fn repos_follows_two_pages() {
        let server = MockServer::start();
        let page2 = server.url("/user/repos?per_page=100&page=2");
        server.mock(|when, then| {
            when.method(GET)
                .path("/user/repos")
                .query_param("per_page", "100")
                .query_param_missing("page");
            then.status(200)
                .header(
                    "Link",
                    format!("<{page2}>; rel=\"next\", <{page2}>; rel=\"last\""),
                )
                .json_body(serde_json::json!([repo_json("a/uno"), repo_json("a/due")]));
        });
        server.mock(|when, then| {
            when.method(GET)
                .path("/user/repos")
                .query_param("page", "2");
            then.status(200)
                .json_body(serde_json::json!([repo_json("b/tre")]));
        });
        let repos = client(&server).repos().unwrap();
        let names: Vec<_> = repos.iter().map(|r| r.full_name.as_str()).collect();
        assert_eq!(names, vec!["a/uno", "a/due", "b/tre"]);
        assert!(repos[0].private);
        assert_eq!(repos[2].clone_url, "https://github.com/b/tre.git");
    }

    #[test]
    fn repos_does_not_follow_a_next_link_to_another_host() {
        let server = MockServer::start();
        server.mock(|when, then| {
            when.method(GET).path("/user/repos");
            then.status(200)
                .header(
                    "Link",
                    "<https://evil.example/user/repos?page=2>; rel=\"next\"",
                )
                .json_body(serde_json::json!([repo_json("a/uno")]));
        });
        let e = format!("{:#}", client(&server).repos().err().unwrap());
        assert!(e.contains("altro indirizzo"), "{e}");
    }

    #[test]
    fn is_under_requires_a_real_boundary() {
        let base = "https://api.github.com";
        assert!(is_under(base, "https://api.github.com"));
        assert!(is_under(base, "https://api.github.com/user/repos?page=2"));
        assert!(is_under(base, "https://api.github.com?x=1"));
        assert!(!is_under(
            base,
            "https://api.github.com.evil.example/user/repos?page=2"
        ));
        assert!(!is_under(base, "https://api.github.com:444/user/repos"));
        assert!(!is_under(base, "https://api.github.comx/"));
        assert!(!is_under(base, "http://api.github.com/user/repos"));
    }

    #[test]
    fn repos_does_not_follow_a_lookalike_host() {
        // Base del mock `http://127.0.0.1:PORT`: `http://127.0.0.1:PORT.evil.example` ne ha il prefisso.
        let server = MockServer::start();
        let lookalike = format!("{}.evil.example/user/repos?page=2", server.base_url());
        server.mock(|when, then| {
            when.method(GET).path("/user/repos");
            then.status(200)
                .header("Link", format!("<{lookalike}>; rel=\"next\""))
                .json_body(serde_json::json!([repo_json("a/uno")]));
        });
        let e = format!("{:#}", client(&server).repos().err().unwrap());
        assert!(e.contains("altro indirizzo"), "{e}");
    }

    #[test]
    fn next_link_parsing() {
        assert_eq!(
            next_link("<https://x/a?page=1>; rel=\"prev\", <https://x/a?page=3>; rel=\"next\"")
                .as_deref(),
            Some("https://x/a?page=3")
        );
        assert_eq!(next_link("<https://x/a?page=1>; rel=\"last\""), None);
        assert_eq!(next_link(""), None);
    }

    #[test]
    fn repo_exists_true_false_and_error() {
        let server = MockServer::start();
        server.mock(|when, then| {
            when.method(GET).path("/repos/o/si");
            then.status(200).json_body(repo_json("o/si"));
        });
        server.mock(|when, then| {
            when.method(GET).path("/repos/o/no");
            then.status(404);
        });
        server.mock(|when, then| {
            when.method(GET).path("/repos/o/boom");
            then.status(500);
        });
        let c = client(&server);
        assert!(c.repo_exists("o", "si").unwrap());
        assert!(!c.repo_exists("o", "no").unwrap());
        assert!(c.repo_exists("o", "boom").is_err());
    }

    #[test]
    fn repo_full_name_uses_githubs_spelling_or_none_on_404() {
        let server = MockServer::start();
        server.mock(|when, then| {
            when.method(GET).path("/repos/DEV/vetrina");
            then.status(200).json_body(repo_json("dev/VETRINA"));
        });
        server.mock(|when, then| {
            when.method(GET).path("/repos/o/vuoto");
            then.status(200).json_body(serde_json::json!({}));
        });
        server.mock(|when, then| {
            when.method(GET).path("/repos/o/no");
            then.status(404);
        });
        let c = client(&server);
        assert_eq!(
            c.repo_full_name("DEV", "vetrina").unwrap().as_deref(),
            Some("dev/VETRINA")
        );
        assert_eq!(
            c.repo_full_name("o", "vuoto").unwrap().as_deref(),
            Some("o/vuoto")
        );
        assert_eq!(c.repo_full_name("o", "no").unwrap(), None);
    }

    #[test]
    fn create_repo_posts_to_user_or_org() {
        let server = MockServer::start();
        let user = server.mock(|when, then| {
            when.method(POST)
                .path("/user/repos")
                .json_body(serde_json::json!({"name": "nuovo", "private": true}));
            then.status(201).json_body(repo_json("me/nuovo"));
        });
        let org = server.mock(|when, then| {
            when.method(POST)
                .path("/orgs/studio-org/repos")
                .json_body(serde_json::json!({"name": "pubblico", "private": false}));
            then.status(201).json_body(repo_json("studio-org/pubblico"));
        });
        let c = client(&server);
        assert_eq!(
            c.create_repo("me", "nuovo", true, true).unwrap().full_name,
            "me/nuovo"
        );
        assert_eq!(
            c.create_repo("studio-org", "pubblico", false, false)
                .unwrap()
                .full_name,
            "studio-org/pubblico"
        );
        user.assert();
        org.assert();
    }

    #[test]
    fn path_segments_are_encoded() {
        assert_eq!(enc("a b/c"), "a%20b%2Fc");
        assert_eq!(enc("ok-1._~"), "ok-1._~");
    }

    #[test]
    fn new_reads_the_base_url_from_the_environment() {
        let _g = crate::paths::test_env::lock();
        crate::paths::test_env::set("GHSWITCH_API_URL", "http://localhost:9/");
        assert_eq!(GitHub::new("t").base, "http://localhost:9");
        crate::paths::test_env::unset("GHSWITCH_API_URL");
        assert_eq!(GitHub::new("t").base, DEFAULT_BASE);
    }
}
