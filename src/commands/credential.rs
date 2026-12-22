//! `ghswitch credential <get|store|erase>` (nascosto): il credential helper chiamato da git.

use crate::credential::{handle_erase, handle_get, parse_request};
use crate::prompt::Prompter;
use anyhow::Result;
use std::io::{Read, Write};
use std::path::PathBuf;

pub fn run(op: &str, prompter: &dyn Prompter) -> Result<()> {
    // Lo stdin si legge sempre per intero: git non deve trovare la pipe chiusa mentre scrive.
    let mut raw = Vec::new();
    let _ = std::io::stdin().read_to_end(&mut raw);
    let req = parse_request(&String::from_utf8_lossy(&raw));
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));

    let out = match op {
        "get" => match handle_get(&req, &cwd, prompter) {
            Ok(out) => out,
            Err(e) => {
                eprintln!("ghswitch: {e:#}");
                "quit=1\n".to_string()
            }
        },
        "erase" => {
            if let Err(e) = handle_erase(&req, &cwd) {
                eprintln!("ghswitch: {e:#}");
            }
            String::new()
        }
        // `store` e operazioni sconosciute: nulla da fare.
        _ => String::new(),
    };
    let mut stdout = std::io::stdout();
    stdout.write_all(out.as_bytes())?;
    stdout.flush()?;
    Ok(())
}
