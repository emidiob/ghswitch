//! Il server per gli agenti AI, provato come lo userebbe un agente.
mod common;

use common::TestEnv;
use ghswitch::accounts::Account;
use serde_json::{Value, json};
use std::path::Path;

fn talk(env: &TestEnv, messages: &[Value]) -> Vec<Value> {
    let input: String = messages.iter().map(|m| format!("{m}\n")).collect();
    let out = env
        .cmd()
        .arg("mcp")
        .env("GHSWITCH_API_URL", "http://127.0.0.1:9")
        .env("GHSWITCH_SKIP_SCAN", "1")
        .write_stdin(input)
        .assert()
        .success();
    String::from_utf8(out.get_output().stdout.clone())
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).expect("solo JSON su stdout"))
        .collect()
}

/// Il testo di risposta e se è un errore.
fn call(env: &TestEnv, tool: &str, args: Value) -> (String, bool) {
    let all = talk(
        env,
        &[
            json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": tool, "arguments": args } }),
        ],
    );
    let r = &all[0]["result"];
    (
        r["content"][0]["text"].as_str().unwrap().to_string(),
        r["isError"].as_bool().unwrap(),
    )
}

fn ready() -> TestEnv {
    let env = TestEnv::new();
    let account = Account {
        name: "studio".into(),
        login: "elenab".into(),
        commit_name: "Elena".into(),
        commit_email: "elena@example.com".into(),
        owners: vec!["devstudio".into()],
    };
    env.seed_accounts(&[account], Some("studio"));
    std::fs::write(
        env.config_dir.join("app.json"),
        json!({ "roots": [env.work] }).to_string(),
    )
    .unwrap();
    env
}

fn write(dir: &Path, file: &str, text: &str) {
    std::fs::write(dir.join(file), text).unwrap();
}

#[test]
fn speaks_the_protocol() {
    let env = ready();
    let all = talk(
        &env,
        &[
            json!({ "jsonrpc": "2.0", "id": 0, "method": "initialize", "params": { "protocolVersion": "2025-06-18" } }),
            json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }),
            json!({ "jsonrpc": "2.0", "id": "a", "method": "tools/list" }),
            json!({ "jsonrpc": "2.0", "id": 2, "method": "boh" }),
            json!({ "jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": { "name": "delete_repo" } }),
        ],
    );
    assert_eq!(all.len(), 4, "alle notifiche non si risponde");
    assert_eq!(all[0]["result"]["protocolVersion"], "2025-06-18");
    assert_eq!(all[1]["id"], "a");
    let tools = all[1]["result"]["tools"].as_array().unwrap();
    assert!(tools.iter().all(|t| t["inputSchema"]["type"] == "object"));
    assert_eq!(all[2]["error"]["code"], -32601);
    assert_eq!(all[3]["error"]["code"], -32602);
}

#[test]
fn finds_what_does_not_add_up() {
    let env = ready();
    let url = "https://github.com/devstudio/sito.git";
    let a = env.repo("sito", Some(url));
    env.repo("sito-copia", Some(url));
    env.repo("altro", Some("git@github.com:devstudio/altro.git"));
    write(&a, "x.txt", "ciao\n");
    let (text, failed) = call(&env, "find_problems", json!({}));
    assert!(!failed, "{text}");
    let all: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(all["projects_checked"], 3);
    assert_eq!(all["github_checked"], false);
    for kind in ["not_active", "token", "duplicate", "different_name"] {
        assert!(
            text.contains(&format!("\"kind\":\"{kind}\"")),
            "{kind}: {text}"
        );
    }
    assert!(text.contains("\"fix\":\"use_https\""), "{text}");
}

#[test]
fn a_removed_project_leaves_the_list_and_comes_back() {
    let env = ready();
    let dir = env.repo("sito", None);
    let project = json!({ "project": dir });
    assert!(call(&env, "list_projects", json!({})).0.contains("sito"));
    assert!(!call(&env, "hide_project", project.clone()).1);
    assert_eq!(call(&env, "list_projects", json!({})).0, "[]");
    assert!(call(&env, "unhide_project", json!({})).0.contains("sito"));
    assert!(!call(&env, "unhide_project", project).1);
    assert!(call(&env, "list_projects", json!({})).0.contains("sito"));
    assert!(dir.join(".git").is_dir());
}

#[test]
fn secrets_do_not_reach_the_agent() {
    let env = ready();
    let dir = env.repo("sito", None);
    let key = format!("ghp_{}", "aB3dE5fG7hJ9kL1mN3pQ5rS7tU9vW1xY3zA5");
    write(
        &dir,
        "a.js",
        &format!("const uno = 1;\nconst k = \"{key}\";\n"),
    );
    write(&dir, ".env", "NOME=tranquillo\n");
    let show = |file: &str| {
        call(
            &env,
            "show_changes",
            json!({ "project": dir, "file": file }),
        )
        .0
    };
    let a = show("a.js");
    assert!(a.contains("const uno") && !a.contains(&key), "{a}");
    assert!(!show(".env").contains("tranquillo"));
}

#[test]
fn stays_inside_the_projects_and_needs_ghswitch_on() {
    let env = ready();
    let outside = env.home.join("segreto");
    std::fs::create_dir_all(&outside).unwrap();
    env.git(&outside, &["init", "-q"]);
    let up = env.work.join("../home/segreto");
    for path in [outside.as_path(), up.as_path(), Path::new("sito")] {
        assert!(call(&env, "project_details", json!({ "project": path })).1);
    }
    let dir = env.repo("sito", None);
    write(&dir, "a.txt", "ciao\n");
    let commit = json!({ "project": dir, "message": "Primo", "files": ["a.txt"] });
    let (text, failed) = call(&env, "commit", commit.clone());
    assert!(failed && text.contains("attiva ghswitch"), "{text}");

    env.cmd().args(["setup", "--yes"]).assert().success();
    let (text, failed) = call(&env, "commit", commit);
    assert!(!failed, "{text}");
    assert_eq!(
        env.git(&dir, &["log", "-1", "--format=%ae %s"]),
        "elena@example.com Primo"
    );

    // Il controllo dei segreti c'è anche se l'agente prova a saltarlo (`talk` imposta la variabile).
    write(
        &dir,
        "k.js",
        &format!(
            "const k = \"ghp_{}\";\n",
            "aB3dE5fG7hJ9kL1mN3pQ5rS7tU9vW1xY3zA5"
        ),
    );
    let commit = json!({ "project": dir, "message": "Chiave", "files": ["k.js"] });
    assert!(call(&env, "commit", commit).1);
    assert_eq!(env.git(&dir, &["log", "-1", "--format=%s"]), "Primo");
}
