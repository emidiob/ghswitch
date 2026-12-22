//! `ghswitch default <nome>`: account per i repo senza remote GitHub.
use crate::accounts::AccountStore;
use crate::lang::tr;
use anyhow::Result;

pub fn run(name: &str) -> Result<()> {
    let mut store = AccountStore::load()?;
    store.set_default(name)?;
    store.save()?;
    println!("{}", tr!("Account predefinito: \"{name}\"."));
    super::sync_after_change(&store)
}
