//! Regola di scelta dell'account (pura) e scrittura della scelta nella config locale del repo.

use crate::accounts::{Account, AccountStore};
use crate::git::Git;
use crate::lang::tr;
use crate::prompt::Prompter;
use crate::remote::parse_github_url;
use anyhow::Result;

/// Chiave della config locale con il nome dell'account scelto.
const KEY_ACCOUNT: &str = "ghswitch.account";

/// Fatti sul repo che servono alla regola di scelta.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepoFacts {
    /// Valore di `ghswitch.account` nella config locale.
    pub explicit: Option<String>,
    /// (nome, URL di fetch) di ogni remote.
    pub remotes: Vec<(String, String)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reason {
    /// Scelta esplicita sul repo (`ghswitch.account`).
    Explicit,
    /// Proprietario del remote associato a un account.
    Owner(String),
    /// Nessun remote GitHub: account predefinito.
    Default,
    /// Nessun remote GitHub e nessun account predefinito.
    NoDefault,
    /// Remote GitHub con proprietario non associato a nessun account.
    UnknownOwner(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Resolution {
    pub account: Option<Account>,
    pub reason: Reason,
}

pub fn repo_facts(git: &Git) -> RepoFacts {
    RepoFacts {
        explicit: git.config_get_local(KEY_ACCOUNT).filter(|v| !v.is_empty()),
        remotes: git.remotes(),
    }
}

/// Proprietario di `origin`; se `origin` manca o non è GitHub, quello del primo remote GitHub.
fn owner_for_repo(facts: &RepoFacts) -> Option<String> {
    let github_owner = |url: &str| parse_github_url(url).map(|r| r.owner);
    facts
        .remotes
        .iter()
        .find(|(name, _)| name == "origin")
        .and_then(|(_, url)| github_owner(url))
        .or_else(|| facts.remotes.iter().find_map(|(_, url)| github_owner(url)))
}

/// Regola di scelta (spec, «Regola di scelta dell'account»).
///
/// 1. `ghswitch.account` se nomina un account esistente (un nome sconosciuto si ignora);
/// 2. proprietario dell'operazione (`op_owner`) o, in sua assenza, di `origin`/primo remote GitHub;
/// 3. nessun remote GitHub → account predefinito.
pub fn resolve(store: &AccountStore, facts: &RepoFacts, op_owner: Option<&str>) -> Resolution {
    if let Some(a) = facts.explicit.as_deref().and_then(|n| store.get(n)) {
        return Resolution {
            account: Some(a.clone()),
            reason: Reason::Explicit,
        };
    }
    let owner = op_owner
        .map(str::to_string)
        .or_else(|| owner_for_repo(facts));
    match owner {
        Some(owner) => match store.owner_of(&owner) {
            Some(a) => Resolution {
                account: Some(a.clone()),
                reason: Reason::Owner(owner),
            },
            None => Resolution {
                account: None,
                reason: Reason::UnknownOwner(owner),
            },
        },
        None => match store.default.as_deref().and_then(|n| store.get(n)) {
            Some(a) => Resolution {
                account: Some(a.clone()),
                reason: Reason::Default,
            },
            None => Resolution {
                account: None,
                reason: Reason::NoDefault,
            },
        },
    }
}

/// Chiede quale account usare per `owner` (credential helper e `pre-commit`). `None` se non si può chiedere o l'utente annulla.
pub fn ask_account(
    store: &AccountStore,
    owner: &str,
    prompter: &dyn Prompter,
) -> Result<Option<Account>> {
    let items: Vec<String> = store
        .accounts
        .iter()
        .map(|a| format!("{} — {} <{}>", a.name, a.login, a.commit_email))
        .collect();
    let title =
        tr!("Il proprietario \"{owner}\" non è associato a nessun account. Quale account usare?");
    Ok(prompter
        .choose(&title, &items)?
        .map(|i| store.accounts[i].clone()))
}

/// Identità dei commit dell'account: (nome, email).
pub fn identity_for(a: &Account) -> (String, String) {
    (a.commit_name.clone(), a.commit_email.clone())
}

/// Scrive nella config locale del repo `ghswitch.account`, `user.name` e `user.email`.
pub fn set_repo_account(git: &Git, a: &Account) -> Result<()> {
    let (name, email) = identity_for(a);
    git.config_set_local(KEY_ACCOUNT, &a.name)?;
    git.config_set_local("user.name", &name)?;
    git.config_set_local("user.email", &email)?;
    Ok(())
}

/// Scrive nella config locale solo `user.name` e `user.email` (non fissa l'account sul repo).
pub fn set_repo_identity(git: &Git, a: &Account) -> Result<()> {
    let (name, email) = identity_for(a);
    git.config_set_local("user.name", &name)?;
    git.config_set_local("user.email", &email)?;
    Ok(())
}

/// Toglie dalla config locale le tre chiavi scritte da `set_repo_account`.
pub fn clear_repo_account(git: &Git) -> Result<()> {
    for key in [KEY_ACCOUNT, "user.name", "user.email"] {
        git.config_unset_local(key)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn acc(name: &str, owners: &[&str]) -> Account {
        Account {
            name: name.into(),
            login: format!("{name}-login"),
            commit_name: format!("{name} Nome"),
            commit_email: format!("{name}@example.com"),
            owners: owners.iter().map(|o| o.to_string()).collect(),
        }
    }

    /// dev → devstudio (predefinito), personale → elenab.
    fn store() -> AccountStore {
        let mut s = AccountStore::default();
        s.add(acc("dev", &["devstudio"])).unwrap();
        s.add(acc("personale", &["elenab"])).unwrap();
        s.set_default("dev").unwrap();
        s
    }

    fn facts(explicit: Option<&str>, remotes: &[(&str, &str)]) -> RepoFacts {
        RepoFacts {
            explicit: explicit.map(str::to_string),
            remotes: remotes
                .iter()
                .map(|(n, u)| (n.to_string(), u.to_string()))
                .collect(),
        }
    }

    fn name(r: &Resolution) -> Option<&str> {
        r.account.as_ref().map(|a| a.name.as_str())
    }

    #[test]
    fn explicit_wins_over_owner() {
        let f = facts(
            Some("personale"),
            &[("origin", "https://github.com/devstudio/x")],
        );
        let r = resolve(&store(), &f, None);
        assert_eq!(name(&r), Some("personale"));
        assert_eq!(r.reason, Reason::Explicit);
    }

    #[test]
    fn explicit_unknown_name_falls_through() {
        let f = facts(
            Some("ghost"),
            &[("origin", "https://github.com/devstudio/x")],
        );
        let r = resolve(&store(), &f, None);
        assert_eq!(name(&r), Some("dev"));
        assert_eq!(r.reason, Reason::Owner("devstudio".into()));
    }

    #[test]
    fn op_owner_beats_origin() {
        let f = facts(None, &[("origin", "https://github.com/devstudio/x")]);
        let r = resolve(&store(), &f, Some("elenab"));
        assert_eq!(name(&r), Some("personale"));
        assert_eq!(r.reason, Reason::Owner("elenab".into()));
    }

    #[test]
    fn origin_preferred_over_other_remotes() {
        let f = facts(
            None,
            &[
                ("upstream", "https://github.com/elenab/x"),
                ("origin", "https://github.com/devstudio/x"),
            ],
        );
        let r = resolve(&store(), &f, None);
        assert_eq!(name(&r), Some("dev"));
    }

    #[test]
    fn first_github_remote_if_no_origin() {
        let f = facts(
            None,
            &[
                ("gl", "https://gitlab.com/a/b"),
                ("up", "https://github.com/devstudio/x"),
            ],
        );
        let r = resolve(&store(), &f, None);
        assert_eq!(name(&r), Some("dev"));
        assert_eq!(r.reason, Reason::Owner("devstudio".into()));
    }

    #[test]
    fn non_github_origin_falls_back_to_first_github_remote() {
        let f = facts(
            None,
            &[
                ("origin", "https://gitlab.com/a/b"),
                ("up", "https://github.com/elenab/x"),
            ],
        );
        assert_eq!(name(&resolve(&store(), &f, None)), Some("personale"));
    }

    #[test]
    fn no_github_remote_uses_default() {
        let f = facts(None, &[("origin", "https://gitlab.com/a/b")]);
        let r = resolve(&store(), &f, None);
        assert_eq!(name(&r), Some("dev"));
        assert_eq!(r.reason, Reason::Default);
        let r = resolve(&store(), &facts(None, &[]), None);
        assert_eq!(r.reason, Reason::Default);
    }

    #[test]
    fn no_default_configured() {
        let mut s = store();
        s.default = None;
        let r = resolve(&s, &facts(None, &[]), None);
        assert!(r.account.is_none());
        assert_eq!(r.reason, Reason::NoDefault);
    }

    #[test]
    fn unknown_owner() {
        let f = facts(None, &[("origin", "https://github.com/someoneelse/x")]);
        let r = resolve(&store(), &f, None);
        assert!(r.account.is_none());
        assert_eq!(r.reason, Reason::UnknownOwner("someoneelse".into()));
    }

    #[test]
    fn unknown_op_owner_does_not_fall_back_to_origin() {
        let f = facts(None, &[("origin", "https://github.com/devstudio/x")]);
        let r = resolve(&store(), &f, Some("altro"));
        assert!(r.account.is_none());
        assert_eq!(r.reason, Reason::UnknownOwner("altro".into()));
    }

    #[test]
    fn ssh_remote_still_resolves_owner() {
        let f = facts(None, &[("origin", "git@github.com:devstudio/x.git")]);
        assert_eq!(name(&resolve(&store(), &f, None)), Some("dev"));
    }

    #[test]
    fn owner_match_is_case_insensitive() {
        let f = facts(None, &[("origin", "https://GitHub.com/DevStudio/x")]);
        let r = resolve(&store(), &f, None);
        assert_eq!(name(&r), Some("dev"));
        assert_eq!(r.reason, Reason::Owner("DevStudio".into()));
    }

    #[test]
    fn default_naming_a_missing_account_counts_as_no_default() {
        let mut s = store();
        s.default = Some("sparito".into());
        let r = resolve(&s, &facts(None, &[]), None);
        assert_eq!(r.reason, Reason::NoDefault);
    }

    #[test]
    fn identity_is_commit_name_and_email() {
        assert_eq!(
            identity_for(&acc("dev", &[])),
            ("dev Nome".to_string(), "dev@example.com".to_string())
        );
    }
}
