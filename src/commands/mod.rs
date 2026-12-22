//! Un modulo per sottocomando; `main.rs` si limita a smistare.

pub mod add;
pub mod clone;
pub mod credential;
pub mod debug_prompt;
pub mod default;
pub mod doctor;
pub mod hooks;
pub mod list;
pub mod owner;
pub mod remove;
pub mod repos;
pub mod scan;
pub mod setup;
pub mod status;
pub mod uninstall;
pub mod use_;

use crate::accounts::AccountStore;
use crate::gitconfig;
use crate::lang::tr;
use anyhow::Result;

/// `ghswitch setup` è già stato fatto: nella config globale c'è il blocco ghswitch.
pub(crate) fn setup_done() -> Result<bool> {
    Ok(gitconfig::read_global()?.is_some_and(|text| gitconfig::has_block(&text)))
}

/// Dopo una modifica agli account: aggiorna i file d'identità e, solo se `ghswitch setup` è già stato
/// fatto (c'è il blocco ghswitch nella config globale), anche il blocco. Altrimenti non tocca la
/// config git dell'utente e ricorda di lanciare `setup`.
pub(crate) fn sync_after_change(store: &AccountStore) -> Result<()> {
    if setup_done()? {
        gitconfig::sync_global(store)
    } else {
        gitconfig::write_identity_files(store)?;
        println!("{}", tr!("Per attivarlo lancia `ghswitch setup`."));
        Ok(())
    }
}
