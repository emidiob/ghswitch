//! Ogni testo che si traduce mentre il programma gira (le finestre e l'aiuto) c'è in ogni lingua, e i
//! cataloghi non contengono testi che non usa più nessuno. Quelli di `tr!`/`ts!` li controlla già il
//! compilatore.

mod common;

use common::TestEnv;
use regex::Regex;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn catalogs() -> Vec<(String, BTreeMap<String, String>)> {
    std::fs::read_dir(root().join("lang"))
        .unwrap()
        .map(|e| {
            let path = e.unwrap().path();
            let text = std::fs::read_to_string(&path).unwrap();
            let words = serde_json::from_str(&text).unwrap();
            (path.file_name().unwrap().to_string_lossy().into(), words)
        })
        .collect()
}

fn read(dir: &Path, ext: &str, out: &mut String) {
    for e in std::fs::read_dir(dir).unwrap() {
        let path = e.unwrap().path();
        if path.is_dir() {
            read(&path, ext, out);
        } else if path.extension().is_some_and(|x| x == ext) {
            out.push_str(&std::fs::read_to_string(&path).unwrap());
        }
    }
}

/// I testi di `t("…")` e quelli segnati nell'HTML.
fn window_texts() -> BTreeSet<String> {
    let mut js = String::new();
    read(&root().join("app/ui"), "js", &mut js);
    let mut html = String::new();
    read(&root().join("app/ui"), "html", &mut html);
    let mut out: BTreeSet<String> = Regex::new(r#"\bt\(("(?:[^"\\]|\\.)*")"#)
        .unwrap()
        .captures_iter(&js)
        .map(|c| serde_json::from_str(&c[1]).unwrap())
        .collect();
    for re in [r"data-t>([^<]+)<", r#"data-t-label="([^"]+)""#] {
        out.extend(
            Regex::new(re)
                .unwrap()
                .captures_iter(&html)
                .map(|c| c[1].to_string()),
        );
    }
    assert!(out.len() > 100, "{}", out.len());
    out
}

/// I commenti `///` dei comandi: clap li usa come testi d'aiuto.
fn help_texts() -> BTreeSet<String> {
    let cli = std::fs::read_to_string(root().join("src/cli.rs")).unwrap();
    let commands = cli.split("/// Testi di aiuto di clap").next().unwrap();
    commands
        .lines()
        .filter_map(|l| l.trim().strip_prefix("/// ").map(String::from))
        .collect()
}

fn values(text: &str) -> Vec<String> {
    let mut v: Vec<String> = Regex::new(r"\{\w+\}")
        .unwrap()
        .find_iter(text)
        .map(|m| m.as_str().to_string())
        .collect();
    v.sort();
    v
}

#[test]
fn windows_and_help_are_translated_in_every_language() {
    for (file, words) in catalogs() {
        for text in window_texts().iter().chain(&help_texts()) {
            // clap toglie il punto finale dai commenti.
            let text = text
                .strip_suffix('.')
                .filter(|t| words.contains_key(*t))
                .unwrap_or(text);
            let Some(translated) = words.get(text) else {
                panic!("manca in {file}: {text}");
            };
            assert_eq!(values(text), values(translated), "{file}: {text}");
        }
    }
}

#[test]
fn catalogs_have_no_unused_texts() {
    let mut used = window_texts();
    used.extend(help_texts());
    let mut rust = String::new();
    read(&root().join("src"), "rs", &mut rust);
    read(&root().join("app/src-tauri/src"), "rs", &mut rust);
    let joined = Regex::new(r"\\\n\s*").unwrap();
    for c in Regex::new(r#"(?s)\bt[rs]!\(\s*("(?:[^"\\]|\\.)*")"#)
        .unwrap()
        .captures_iter(&rust)
    {
        let one_line = joined
            .replace_all(&c[1], "")
            .replace(r"\'", "'")
            .replace('\n', r"\n");
        used.insert(serde_json::from_str(&one_line).unwrap());
    }
    for (file, words) in catalogs() {
        for text in words.keys() {
            assert!(
                used.contains(text) || text == "Italiano" || used.contains(&format!("{text}.")),
                "{file} traduce un testo che non c'è più: {text}"
            );
        }
    }
}

fn english(env: &TestEnv, args: &[&str]) -> String {
    let out = env
        .cmd()
        .env("GHSWITCH_LANG", "en")
        .args(args)
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr)
}

#[test]
fn the_command_line_speaks_english() {
    let env = TestEnv::new();
    let help = english(&env, &["--help"]);
    assert!(
        help.starts_with("Makes git use the right GitHub account"),
        "{help}"
    );
    assert!(
        help.contains("Usage:") && help.contains("Commands:"),
        "{help}"
    );
    assert!(help.contains("Show this help"), "{help}");
    for command in [
        "setup", "add", "use", "owner", "repos", "clone", "scan", "doctor",
    ] {
        let help = english(&env, &[command, "--help"]);
        for italian in ["Uso:", "Opzioni:", " il ", " della ", " senza ", " di "] {
            assert!(!help.contains(italian), "{command}: {help}");
        }
    }
    let error = english(&env, &["default", "nessuno"]);
    assert!(error.contains("Error: "), "{error}");
}

#[test]
fn the_choice_in_the_settings_file_is_used() {
    let env = TestEnv::new();
    std::fs::create_dir_all(&env.config_dir).unwrap();
    std::fs::write(env.config_dir.join("language"), "en\n").unwrap();
    let out = env
        .cmd()
        .env_remove("GHSWITCH_LANG")
        .arg("--help")
        .output()
        .unwrap();
    assert!(String::from_utf8_lossy(&out.stdout).contains("Usage:"));
}
