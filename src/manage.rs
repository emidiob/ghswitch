//! Gestire un repo su GitHub dall'app: chi lo vede, la descrizione, le persone, archiviarlo ed
//! eliminarlo. E sapere se è uscita una versione nuova di ghswitch.

use crate::accounts::AccountStore;
use crate::commands::owner::{client_for, valid_owner};
use crate::github::{GitHub, Invite, Person};
use crate::lang::tr;
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};

#[derive(Serialize, Debug, Clone, PartialEq)]
pub struct RepoDetails {
    pub full_name: String,
    pub private: bool,
    pub archived: bool,
    pub description: String,
    /// L'account può cambiare le impostazioni del repo.
    pub admin: bool,
    /// Il token può eliminare i repo (di solito no: si fa da GitHub).
    pub can_delete: bool,
    /// Il proprietario del repo non è tra le persone.
    pub people: Vec<Person>,
    /// Inviti mandati e non ancora accettati.
    pub invites: Vec<Invite>,
}

/// Solo ciò che cambia.
#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq)]
pub struct RepoEdit {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub private: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub archived: Option<bool>,
}

fn open(full: &str) -> Result<(GitHub, &str, &str)> {
    let (owner, repo) = full
        .split_once('/')
        .with_context(|| tr!("Nome del progetto non valido"))?;
    let store = AccountStore::load()?;
    let Some(account) = store.owner_of(owner) else {
        bail!("{}", tr!("Nessun account gestisce {owner}."));
    };
    Ok((client_for(account)?, owner, repo))
}

pub fn details(full: &str) -> Result<RepoDetails> {
    let (gh, owner, repo) = open(full)?;
    let r = gh.repo(owner, repo)?;
    let admin = r.permissions.admin;
    let (people, invites) = if admin {
        (gh.people(owner, repo)?, gh.invites(owner, repo)?)
    } else {
        (Vec::new(), Vec::new())
    };
    Ok(RepoDetails {
        private: r.private,
        archived: r.archived,
        description: r.description.unwrap_or_default(),
        admin,
        can_delete: admin && gh.user()?.1.iter().any(|s| s == "delete_repo"),
        people: people
            .into_iter()
            .filter(|p| !p.login.eq_ignore_ascii_case(owner))
            .collect(),
        invites,
        full_name: r.full_name,
    })
}

pub fn update(full: &str, edit: &RepoEdit) -> Result<()> {
    let (gh, owner, repo) = open(full)?;
    gh.edit_repo(owner, repo, edit)
}

/// Invita `login` a lavorare sul repo. `false` se ne faceva già parte.
pub fn invite(full: &str, login: &str, can_write: bool) -> Result<bool> {
    let login = login.trim().trim_start_matches('@');
    if !valid_owner(login) {
        bail!("{}", tr!("«{login}» non è un nome utente di GitHub."));
    }
    let (gh, owner, repo) = open(full)?;
    if gh.user_exists(login)? {
        gh.invite(owner, repo, login, if can_write { "push" } else { "pull" })
    } else {
        bail!("{}", tr!("Su GitHub non c'è nessun utente «{login}»."))
    }
}

pub fn remove_person(full: &str, login: &str) -> Result<()> {
    let (gh, owner, repo) = open(full)?;
    gh.remove_person(owner, repo, login)
}

pub fn cancel_invite(full: &str, id: u64) -> Result<()> {
    let (gh, owner, repo) = open(full)?;
    gh.cancel_invite(owner, repo, id)
}

/// Elimina il repo da GitHub. `typed` è il nome che si è riscritto per conferma.
pub fn delete(full: &str, typed: &str) -> Result<()> {
    let (gh, owner, repo) = open(full)?;
    if typed.trim() != repo {
        bail!(
            "{}",
            tr!("Per eliminarlo scrivi il suo nome esatto: {repo}")
        );
    }
    gh.delete_repo(owner, repo)
}

#[derive(Serialize, Debug, Clone, PartialEq)]
pub struct NewVersion {
    pub version: String,
    /// La pagina da cui scaricarla.
    pub page: String,
}

/// Cerca una versione più recente di `current` nel repo pubblico numero `id`. Non serve un account e
/// a GitHub non si dice niente di chi lo chiede.
pub fn newer(id: &str, current: &str) -> Result<Option<NewVersion>> {
    let gh = GitHub::anonymous();
    let Some((page, version)) = gh.published_version(id)? else {
        return Ok(None);
    };
    let number = |v: &str| -> Option<Vec<u64>> { v.split('.').map(|n| n.parse().ok()).collect() };
    let newer = matches!((number(&version), number(current)), (Some(a), Some(b)) if a > b);
    Ok((newer && page.starts_with("https://github.com/")).then_some(NewVersion { version, page }))
}
