//! `ghswitch debug-prompt` (nascosto): prova le domande all'utente e stampa le risposte.

use crate::prompt::Prompter;
use anyhow::Result;

pub fn run(prompter: &dyn Prompter) -> Result<()> {
    let items: Vec<String> = ["Prima voce", "Seconda voce", "Terza voce"]
        .map(String::from)
        .to_vec();
    match prompter.choose("Scegli una voce", &items)? {
        Some(i) => println!("choose: {} ({i})", items[i]),
        None => println!("choose: nessuna risposta"),
    }
    match prompter.choose_many("Scegli una o più voci", &items, &[true, false, false])? {
        Some(v) => println!("choose_many: {v:?}"),
        None => println!("choose_many: nessuna risposta"),
    }
    match prompter.confirm("Confermi?", true)? {
        Some(b) => println!("confirm: {}", if b { "sì" } else { "no" }),
        None => println!("confirm: nessuna risposta"),
    }
    Ok(())
}
