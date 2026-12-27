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

#[cfg(unix)]
mod windows {
    //! Le finestre, con uno script al posto dell'app: risponde quando compare il file `answer`.
    use super::*;
    use std::io::{BufRead, BufReader, Write};
    use std::os::unix::fs::PermissionsExt;
    use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

    struct Agent {
        child: Child,
        to: Option<ChildStdin>,
        from: BufReader<ChildStdout>,
    }

    impl Agent {
        fn start(env: &TestEnv, api: &str) -> Self {
            let mut cmd = Command::new(env!("CARGO_BIN_EXE_ghswitch"));
            cmd.arg("mcp")
                .env("HOME", &env.home)
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .env("GIT_CONFIG_GLOBAL", &env.gitconfig)
                .env("GHSWITCH_CONFIG_DIR", &env.config_dir)
                .env("GHSWITCH_TOKEN_FILE", &env.token_file)
                .env("GHSWITCH_BIN", env!("CARGO_BIN_EXE_ghswitch"))
                .env("GHSWITCH_API_URL", api)
                .env("GHSWITCH_MCP_PATIENCE_MS", "1500")
                .env("GHSWITCH_TEST_ACTOR", "")
                .env_remove("GHSWITCH_AGENT")
                .env_remove("GHSWITCH_TEST_ANSWERS")
                .stdin(Stdio::piped())
                .stdout(Stdio::piped());
            let mut child = cmd.spawn().unwrap();
            let to = child.stdin.take();
            let from = BufReader::new(child.stdout.take().unwrap());
            let mut agent = Self { child, to, from };
            agent.send(json!({ "jsonrpc": "2.0", "id": "i", "method": "initialize",
                "params": { "clientInfo": { "name": "agente-di-prova" } } }));
            agent.read();
            agent
        }

        fn send(&mut self, message: Value) {
            writeln!(self.to.as_mut().unwrap(), "{message}").unwrap();
        }

        fn ask(&mut self, id: &str, tool: &str, args: Value) {
            self.send(json!({ "jsonrpc": "2.0", "id": id, "method": "tools/call",
                "params": { "name": tool, "arguments": args } }));
        }

        fn read(&mut self) -> Value {
            let mut line = String::new();
            self.from.read_line(&mut line).unwrap();
            serde_json::from_str(&line).expect("una risposta")
        }

        /// La risposta a `id` e se è un errore.
        fn answer(&mut self, id: &str) -> (String, bool) {
            let r = self.read();
            assert_eq!(r["id"], id, "{r}");
            let text: Vec<&str> = r["result"]["content"]
                .as_array()
                .unwrap()
                .iter()
                .map(|c| c["text"].as_str().unwrap())
                .collect();
            (text.join("\n"), r["result"]["isError"].as_bool().unwrap())
        }
    }

    impl Agent {
        /// Aspetta che si apra la finestra: il primo commit può metterci un po'.
        fn window(&mut self, id: &str, project: &Path) {
            let mut text = self.answer(id).0;
            for n in 0..30 {
                if text.contains("opened a window") {
                    return;
                }
                assert!(text.starts_with("Still working"), "{text}");
                let id = format!("w{n}");
                self.ask(&id, "wait_for_result", json!({ "project": project }));
                text = self.answer(&id).0;
            }
            panic!("nessuna finestra");
        }

        /// Il risultato finale, per quanto sia lento il computer.
        fn result(&mut self, project: &Path) -> (String, bool) {
            for n in 0..30 {
                let id = format!("r{n}");
                self.ask(&id, "wait_for_result", json!({ "project": project }));
                let (text, failed) = self.answer(&id);
                if !text.starts_with("Not finished") && !text.starts_with("Still working") {
                    return (text, failed);
                }
            }
            panic!("nessun risultato");
        }
    }

    /// Il testo di un file scritto da un altro processo.
    fn appears(file: &str) -> String {
        for _ in 0..200 {
            if let Ok(text) = std::fs::read_to_string(file)
                && text.ends_with('\n')
            {
                return text;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        panic!("{file} non compare");
    }

    impl Drop for Agent {
        fn drop(&mut self) {
            self.to.take();
            let _ = self.child.wait();
        }
    }

    /// Un progetto con un file segreto da approvare, e la finestra finta.
    fn with_secret() -> (TestEnv, std::path::PathBuf, std::path::PathBuf) {
        let env = ready();
        env.cmd().args(["setup", "--yes"]).assert().success();
        let dir = env.repo("sito", None);
        let key = "aB3dE5fG7hJ9kL1mN3pQ5rS7tU9vW1xY3zA5";
        write(&dir, "k.js", &format!("const k = \"ghp_{key}\";\n"));
        write(&dir, "a.txt", "ciao\n");
        let app = env.work.join("../finestra");
        let answer = env.work.join("../answer");
        let script = format!(
            "#!/bin/sh\ncat >/dev/null\necho \"$GHSWITCH_AGENT|$GHSWITCH_ASK_MARK\" > '{0}.seen'\n\
             n=0; while [ ! -f '{0}' ] && [ $n -lt 200 ]; do sleep 0.1; n=$((n+1)); done\n\
             if [ -f '{0}' ]; then cat '{0}'; else echo '{{\"kind\":\"cancelled\"}}'; fi\n",
            answer.display()
        );
        std::fs::write(&app, script).unwrap();
        std::fs::set_permissions(&app, std::fs::Permissions::from_mode(0o755)).unwrap();
        let app = app.canonicalize().unwrap();
        std::fs::write(env.config_dir.join("app-path"), app.display().to_string()).unwrap();
        (env, dir, answer)
    }

    #[test]
    fn a_window_does_not_block_the_agent_and_a_no_is_a_no() {
        let (env, dir, answer) = with_secret();
        let other = env.repo("altro", None);
        let mut agent = Agent::start(&env, "http://127.0.0.1:9");
        let commit = json!({ "project": dir, "message": "Chiave", "files": ["k.js"] });
        agent.ask("1", "commit", commit.clone());
        // Un altro progetto risponde subito, anche con la finestra aperta.
        agent.ask("2", "history", json!({ "project": other }));
        assert!(!agent.answer("2").1);
        agent.window("1", &dir);
        // Sullo stesso progetto si guarda, ma non si cambia.
        agent.ask("3", "project_details", json!({ "project": dir }));
        assert!(!agent.answer("3").1);
        agent.ask("4", "commit", commit);
        assert!(agent.answer("4").1);

        let seen = appears(&format!("{}.seen", answer.display()));
        let (who, mark) = seen.trim().split_once('|').unwrap();
        assert_eq!(who, "agente-di-prova");
        let touched = || std::fs::metadata(mark).unwrap().modified().unwrap();
        let before = touched();
        agent.ask("5", "wait_for_result", json!({ "project": dir }));
        let (text, _) = agent.answer("5");
        assert!(text.contains("opened a window"), "{text}");
        assert!(touched() > before, "la finestra torna davanti");

        std::fs::write(&answer, "{\"kind\":\"cancelled\"}").unwrap();
        let (text, failed) = agent.result(&dir);
        assert!(failed && text.contains("refused"), "{text}");
        assert!(!text.contains("--no-verify"), "{text}");
        assert!(!Path::new(mark).exists());
        agent.ask("7", "wait_for_result", json!({ "project": dir }));
        assert!(agent.answer("7").0.contains("Nothing is running"));
    }

    #[test]
    fn an_approval_completes_the_commit() {
        let (env, dir, answer) = with_secret();
        let mut agent = Agent::start(&env, "http://127.0.0.1:9");
        let commit = json!({ "project": dir, "message": "Chiave", "files": ["k.js"] });
        agent.ask("1", "commit", commit);
        agent.window("1", &dir);
        // La prima voce è «pubblica»; con un solo file c'è una sola domanda.
        std::fs::write(&answer, "{\"kind\":\"index\",\"value\":0}").unwrap();
        let (text, failed) = agent.result(&dir);
        assert!(!failed, "{text}");
        assert_eq!(env.git(&dir, &["log", "-1", "--format=%s"]), "Chiave");
    }

    #[test]
    fn repos_already_here_are_recognized() {
        let env = ready();
        env.seed_token("studio", "x");
        let server = httpmock::MockServer::start();
        let repo = |name: &str| {
            json!({ "full_name": format!("devstudio/{name}"), "private": true,
            "updated_at": "2026-01-01T00:00:00Z", "clone_url": "x" })
        };
        let names = ["sito", "vecchio", "avanti", "Solo-Nome", "manca"];
        server.mock(|when, then| {
            when.method("GET").path("/user/repos");
            then.status(200)
                .json_body(names.iter().map(|n| repo(n)).collect::<Value>());
        });
        let linked = env.repo("sito", Some("https://github.com/devstudio/sito.git"));
        write(&linked, "nuovo.txt", "solo qui\n");
        write(&linked, ".gitignore", "privato.txt\n");
        write(&linked, "privato.txt", "x\n");
        let renamed = env.repo("Nome Nuovo", None);
        env.commit_empty(&renamed, "Primo");
        let head = env.git(&renamed, &["rev-parse", "HEAD"]);
        let unknown = "1234567890123456789012345678901234567890";
        for (name, commits) in [
            ("vecchio", vec![head.as_str()]),
            ("avanti", vec![unknown, head.as_str()]),
            ("Solo-Nome", vec![unknown]),
            ("manca", vec![unknown]),
        ] {
            let body: Value = commits.iter().map(|c| json!({ "sha": c })).collect();
            server.mock(|when, then| {
                when.method("GET")
                    .path(format!("/repos/devstudio/{name}/commits"));
                then.status(200).json_body(body);
            });
        }
        std::fs::create_dir_all(env.work.join("solo nome")).unwrap();
        write(&env.work.join("solo nome"), "a.txt", "x");

        let mut agent = Agent::start(&env, &server.base_url());
        agent.ask("1", "list_github_repos", json!({}));
        let all: Value = serde_json::from_str(&agent.answer("1").0).unwrap();
        let of = |name: &str| {
            let list = all["repos"].as_array().unwrap();
            let full = format!("devstudio/{name}");
            list.iter().find(|r| r["full_name"] == full).unwrap()["local"].clone()
        };
        assert_eq!(of("sito")["how"], "linked");
        assert_eq!(of("sito")["changed_files"], 2);
        assert_eq!(of("vecchio")["how"], "same_history");
        assert_eq!(of("vecchio")["has_everything"], true);
        assert_eq!(of("vecchio")["name"], "Nome Nuovo");
        assert_eq!(of("avanti")["has_everything"], false);
        assert_eq!(of("Solo-Nome")["how"], "same_name");
        assert_eq!(of("Solo-Nome")["git"], false);
        assert_eq!(of("manca"), Value::Null);

        agent.ask("2", "project_details", json!({ "project": linked }));
        let details: Value = serde_json::from_str(&agent.answer("2").0).unwrap();
        assert_eq!(details["ignored"], json!(["privato.txt"]));
        // Senza commit in comune non si collega.
        agent.ask(
            "3",
            "link_to_repo",
            json!({ "project": renamed, "repo": "devstudio/manca" }),
        );
        let (text, failed) = agent.answer("3");
        assert!(failed && text.contains("share no commits"), "{text}");
    }
}

#[test]
fn rules_and_activity_are_readable_by_every_agent() {
    let env = ready();
    env.cmd().args(["setup", "--yes"]).assert().success();
    let dir = env.repo("sito", None);
    std::fs::write(
        env.config_dir.join("rules.json"),
        json!({ "everywhere": { "never": ["clienti/"], "note": "Niente nomi di clienti" } })
            .to_string(),
    )
    .unwrap();
    let ask = json!({ "project": dir, "files": ["clienti/a.txt", ".env", "b.txt"] });
    let (text, failed) = call(&env, "read_rules", ask);
    assert!(!failed, "{text}");
    let r: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(r["every_project"]["note"], "Niente nomi di clienti");
    assert_eq!(
        r["files"],
        json!({ "clienti/a.txt": "never", ".env": "ask", "b.txt": "no rule" })
    );
    write(&dir, "a.txt", "ciao\n");
    let commit =
        json!({ "project": dir, "message": "Primo", "files": ["a.txt"], "why": "avvio del sito" });
    assert!(!call(&env, "commit", commit).1);
    let (text, failed) = call(&env, "activity", json!({ "project": dir }));
    assert!(
        !failed && text.contains("avvio del sito") && text.contains("\"agent\":\"AI\""),
        "{text}"
    );
    // Senza destinazione il backup dice cosa fare.
    let (text, failed) = call(&env, "back_up", json!({ "project": dir }));
    assert!(failed && text.contains("Backup"), "{text}");
}
