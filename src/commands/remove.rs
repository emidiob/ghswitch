//! `ghswitch remove <nome>`: cancella l'account e il suo token.
use crate::accounts::{Account, AccountStore};
use crate::git::Git;
use crate::gitconfig;
use crate::lang::tr;
use crate::tokens::token_store;
use anyhow::Result;

/// Toglie dalla config globale `user.name`/`user.email` se sono ancora quelli dell'account rimosso
/// (li aveva scritti `setup` o `default`): senza account predefinito non devono restare in silenzio.
fn drop_stale_identity(removed: &Account) {
    let global = gitconfig::global_path().to_string_lossy().into_owned();
    let git = Git::new(".");
    for (key, value) in [
        ("user.name", &removed.commit_name),
        ("user.email", &removed.commit_email),
    ] {
        let current = git
            .run(&["config", "--file", &global, "--get", key])
            .ok()
            .map(|v| v.trim_end_matches(['\n', '\r']).to_string());
        if current.as_deref() == Some(value.as_str()) {
            let _ = git.run(&["config", "--file", &global, "--unset", key]);
        }
    }
}

pub fn run(name: &str) -> Result<()> {
    if let Some(e) = remove(name)? {
        eprintln!(
            "{}",
            tr!(
                "Attenzione: l'account è stato rimosso ma non sono riuscito a cancellare il suo token: {e:#}"
            )
        );
    }
    Ok(())
}

/// Rimuove l'account; `Some` se è rimosso ma il suo token no. Il token va prima della config globale:
/// se quella non si può scrivere, almeno la chiave non resta.
pub(crate) fn remove(name: &str) -> Result<Option<anyhow::Error>> {
    let mut store = AccountStore::load()?;
    let was_default = store.default.as_deref() == Some(name);
    let removed = store.remove(name)?;
    store.save()?;
    println!("{}", tr!("Account \"{}\" rimosso.", removed.name));
    if !removed.owners.is_empty() {
        println!(
            "{}",
            tr!(
                "Da ora i repo di {} non hanno più un account associato.",
                removed.owners.join(", ")
            )
        );
    }
    let kept_token = token_store().delete(&removed.name).err();
    if kept_token.is_none() {
        println!("{}", tr!("Token di \"{}\" cancellato.", removed.name));
    }
    let installed = super::setup_done()?;
    super::sync_after_change(&store)?;
    if was_default {
        if installed {
            drop_stale_identity(&removed);
        }
        println!(
            "{}",
            tr!("Nessun account predefinito: impostalo con `ghswitch default <nome>`.")
        );
    }
    Ok(kept_token)
}
