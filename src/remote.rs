//! Parsing degli URL dei remote GitHub.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Transport {
    Https,
    Ssh,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteRef {
    pub owner: String,
    pub repo: String,
    pub transport: Transport,
}

const GITHUB_HOST: &str = "github.com";

/// Riconosce un remote GitHub (HTTPS, `ssh://` o forma scp `git@github.com:owner/repo`).
/// Restituisce `None` per host diversi da github.com o percorsi senza `owner/repo`.
pub fn parse_github_url(url: &str) -> Option<RemoteRef> {
    let url = url.trim();
    let (transport, authority, path) = match url.split_once("://") {
        Some((scheme, rest)) => {
            let transport = match scheme.to_ascii_lowercase().as_str() {
                "https" | "http" => Transport::Https,
                "ssh" => Transport::Ssh,
                _ => return None,
            };
            let (authority, path) = rest.split_once('/')?;
            (transport, authority, path)
        }
        None => {
            // Forma scp: [utente@]host:owner/repo
            let (authority, path) = url.split_once(':')?;
            if authority.contains('/') {
                return None;
            }
            (Transport::Ssh, authority, path)
        }
    };
    let host = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
    // Una porta esplicita (`ssh://git@github.com:22/...`) non cambia l'host.
    let host = match host.rsplit_once(':') {
        Some((h, port)) if !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit()) => h,
        _ => host,
    };
    if !host.eq_ignore_ascii_case(GITHUB_HOST) {
        return None;
    }
    let (owner, repo) = split_owner_repo(path)?;
    Some(RemoteRef {
        owner,
        repo,
        transport,
    })
}

/// Interpreta il campo `path` del protocollo credential (`owner/repo.git`).
pub fn parse_credential_path(path: &str) -> Option<(String, String)> {
    split_owner_repo(path.trim())
}

/// Esattamente due segmenti non vuoti; il suffisso `.git` e una `/` finale sono ignorati.
fn split_owner_repo(path: &str) -> Option<(String, String)> {
    let path = path.strip_suffix('/').unwrap_or(path);
    let mut segments = path.split('/');
    let owner = segments.next()?;
    let repo = segments.next()?;
    if segments.next().is_some() {
        return None;
    }
    let repo = repo.strip_suffix(".git").unwrap_or(repo);
    if owner.is_empty() || repo.is_empty() {
        return None;
    }
    Some((owner.to_string(), repo.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn https_basic() {
        let r = parse_github_url("https://github.com/devstudio/Archivio.git").unwrap();
        assert_eq!(
            (r.owner.as_str(), r.repo.as_str(), r.transport),
            ("devstudio", "Archivio", Transport::Https)
        );
    }
    #[test]
    fn https_no_suffix_trailing_slash() {
        assert_eq!(
            parse_github_url("https://github.com/elenab/VETRINA/")
                .unwrap()
                .repo,
            "VETRINA"
        );
    }
    #[test]
    fn https_with_user() {
        assert_eq!(
            parse_github_url("https://elenab@github.com/elenab/VETRINA.git")
                .unwrap()
                .owner,
            "elenab"
        );
    }
    #[test]
    fn https_mixed_case_host() {
        assert_eq!(
            parse_github_url("https://GitHub.com/DevStudio/x")
                .unwrap()
                .owner,
            "DevStudio"
        );
    }
    #[test]
    fn ssh_scp_form() {
        let r = parse_github_url("git@github.com:elenab/appunti.git").unwrap();
        assert_eq!((r.owner.as_str(), r.transport), ("elenab", Transport::Ssh));
    }
    #[test]
    fn ssh_url_form() {
        assert_eq!(
            parse_github_url("ssh://git@github.com/elenab/x.git")
                .unwrap()
                .owner,
            "elenab"
        );
    }
    #[test]
    fn other_host_none() {
        assert!(parse_github_url("https://gitlab.com/a/b.git").is_none());
    }
    #[test]
    fn missing_repo_none() {
        assert!(parse_github_url("https://github.com/elenab").is_none());
    }
    #[test]
    fn credential_path() {
        assert_eq!(
            parse_credential_path("elenab/VETRINA.git"),
            Some(("elenab".into(), "VETRINA".into()))
        );
    }

    // Casi limite aggiuntivi (oltre ai test del piano).
    #[test]
    fn https_git_suffix_and_trailing_slash() {
        assert_eq!(
            parse_github_url("https://github.com/o/r.git/")
                .unwrap()
                .repo,
            "r"
        );
    }
    #[test]
    fn ssh_url_with_port() {
        assert_eq!(
            parse_github_url("ssh://git@github.com:22/o/r")
                .unwrap()
                .repo,
            "r"
        );
    }
    #[test]
    fn scp_mixed_case_host() {
        assert_eq!(
            parse_github_url("git@GitHub.com:DevStudio/x.git")
                .unwrap()
                .owner,
            "DevStudio"
        );
    }
    #[test]
    fn host_lookalike_none() {
        assert!(parse_github_url("https://github.com.evil.io/o/r").is_none());
        assert!(parse_github_url("https://notgithub.com/o/r").is_none());
    }
    #[test]
    fn extra_or_empty_segments_none() {
        assert!(parse_github_url("https://github.com/o/r/tree/main").is_none());
        assert!(parse_github_url("https://github.com/o//r").is_none());
        assert!(parse_github_url("https://github.com//r").is_none());
        assert!(parse_github_url("https://github.com/o/.git").is_none());
    }
    #[test]
    fn unknown_scheme_and_garbage_none() {
        assert!(parse_github_url("ftp://github.com/o/r").is_none());
        assert!(parse_github_url("").is_none());
        assert!(parse_github_url("/local/path/repo").is_none());
    }
    #[test]
    fn credential_path_invalid_none() {
        assert_eq!(parse_credential_path("elenab"), None);
        assert_eq!(parse_credential_path("a/b/c"), None);
        assert_eq!(parse_credential_path(""), None);
    }
}
