//! `ghswitch suggest-rule`: la domanda dietro allo strumento con cui un agente propone una regola.

use crate::actor;
use crate::git::Git;
use crate::lang::{tr, ts};
use crate::policy::{Policy, Rules};
use crate::prompt::{self, Prompter};
use crate::scan::escape;
use anyhow::{Result, bail};

pub fn run(list: &str, pattern: &str, why: &str, prompter: &dyn Prompter) -> Result<()> {
    let git = Git::new(".");
    let mut rule = Rules::default();
    match list {
        "never" => &mut rule.never,
        "ask" => &mut rule.ask,
        "fine" => &mut rule.fine,
        _ => bail!("never, ask, fine"),
    }
    .push(pattern.to_string());
    let rule = rule.tidy()?;
    let shown = escape(pattern.trim());
    let what = match list {
        "never" => tr!("Non pubblicare mai: {shown}"),
        "ask" => tr!("Chiedere ogni volta che cambia: {shown}"),
        _ => tr!("Pubblicare senza chiedere: {shown}"),
    };
    let who = actor::agent().unwrap_or_else(|| "AI".into());
    let title = [
        ts!("ghswitch · regola proposta").to_string(),
        tr!("{who} propone una regola per tutte le AI"),
        what,
        tr!("Motivo: {}", escape(why.trim())),
    ]
    .join("\n");
    let items = [ts!("Accetta la regola"), ts!("Annulla, non la voglio")].map(String::from);
    if prompter.choose(&title, &items)? != Some(0) {
        bail!("{}", prompt::cancelled());
    }
    Policy::change(|all| {
        let project = all.of_mut(&git)?;
        let rules = &mut project.rules;
        rules.never.extend(rule.never);
        rules.ask.extend(rule.ask);
        rules.fine.extend(rule.fine);
        *rules = std::mem::take(rules).tidy()?;
        Ok(())
    })
}
