//! Riga di comando: argomenti, testi d'aiuto e smistamento ai `commands`.

use crate::commands;
use crate::lang::{self, tr, ts};
use clap::{Arg, ArgAction, CommandFactory, FromArgMatches, Parser, Subcommand};

/// Fa usare a git l'account GitHub giusto per ogni repo.
#[derive(Parser)]
#[command(name = "ghswitch", version)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Configura git (config globale, credential helper, identità) con una copia di sicurezza
    Setup {
        /// Conferma senza chiedere
        #[arg(long)]
        yes: bool,
    },
    /// Aggiunge un account GitHub (con `nome` di un account esistente ne sostituisce il token)
    Add {
        /// Nome breve dell'account (es. personale, dev)
        name: Option<String>,
    },
    /// Elenca gli account
    List,
    /// Rimuove un account e il suo token
    Remove {
        /// Nome dell'account
        name: String,
    },
    /// Imposta l'account per i repo senza remote GitHub
    Default {
        /// Nome dell'account
        name: String,
    },
    /// Sceglie l'account per questo progetto (senza nome: lista da cui scegliere)
    Use {
        /// Nome dell'account
        #[arg(conflicts_with = "auto")]
        name: Option<String>,
        /// Toglie la scelta e torna alla regola automatica
        #[arg(long)]
        auto: bool,
    },
    /// Mostra quale account usa questo progetto
    Status,
    /// Corregge il proprietario GitHub del remote origin (senza argomento: lista dei proprietari)
    Owner {
        /// `owner` oppure `owner/repo`
        target: Option<String>,
        /// Crea il repo privato senza chiedere; se esiste già, chiede prima di collegarlo
        #[arg(long, requires = "target")]
        create: bool,
        /// Con `--create`: il repo nuovo è pubblico, lo vedono tutti
        #[arg(long, requires = "create")]
        public: bool,
    },
    /// Elenca i repo GitHub di ogni account, con la copia locale se c'è
    Repos {
        /// Solo questo account
        #[arg(long)]
        account: Option<String>,
        /// Non cercare le copie locali sul disco
        #[arg(long)]
        no_local: bool,
    },
    /// Scarica un repo GitHub già configurato con l'account giusto (senza nome: lista da cui scegliere)
    Clone {
        /// `owner/repo`
        target: Option<String>,
        /// Cartella di destinazione (default: `./<repo>`)
        dest: Option<std::path::PathBuf>,
    },
    /// Cerca segreti e file da rivedere in ciò che stai per pubblicare (esce con 1 se trova qualcosa)
    Scan {
        /// Controlla tutti i file tracciati, non solo modifiche preparate e commit non caricati
        #[arg(long)]
        all: bool,
    },
    /// Controlla i repo locali e la config globale; con --fix corregge identità, blocco e script (mai la storia)
    Doctor {
        /// Cartella in cui cercare i repo (default: la home)
        dir: Option<std::path::PathBuf>,
        /// Corregge ciò che si può correggere senza chiedere
        #[arg(long)]
        fix: bool,
    },
    /// Riporta la config git globale com'era prima di `setup`
    Uninstall,
    /// Credential helper per git (lo lancia git, non l'utente)
    #[command(hide = true)]
    Credential {
        /// get, store o erase
        op: String,
    },
    /// Collega ghswitch agli hook di un repo con un proprio core.hooksPath (es. husky)
    Hooks {
        #[command(subcommand)]
        action: HooksAction,
    },
    /// Hook di git (lo lanciano gli script in core.hooksPath, non l'utente)
    #[command(hide = true)]
    Hook {
        /// Nome dell'hook
        name: String,
        /// Argomenti passati da git
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
    },
    /// Chiede all'utente se accettare una regola proposta da un agente (la lancia il server MCP)
    #[command(hide = true)]
    SuggestRule {
        /// never, ask o fine
        list: String,
        /// Un modello come in .gitignore
        pattern: String,
        /// Il motivo
        #[arg(long)]
        why: String,
    },
    /// Lascia usare ghswitch agli agenti AI, come Claude o Codex (lo avviano loro, col protocollo MCP)
    Mcp,
    /// Prova le domande all'utente (terminale o finestra nativa)
    #[command(hide = true)]
    DebugPrompt,
}

#[derive(Subcommand)]
enum HooksAction {
    /// Aggiunge la chiamata a ghswitch agli script pre-commit, pre-merge-commit, commit-msg e pre-push del core.hooksPath locale
    Install {
        /// Cartella del repo (default: quella corrente)
        dir: Option<std::path::PathBuf>,
    },
}

/// Testi di aiuto di clap nella lingua scelta: descrizioni, intestazioni, `-h`/`--help` e `-V`/`--version`.
/// `ghswitch help <comando>` (che clap scriverebbe in inglese) è gestito da `help_args`.
fn localized(cmd: clap::Command, root: bool) -> clap::Command {
    let has_subcommands = cmd.get_subcommands().any(|c| !c.is_hide_set());
    let has_positionals = cmd.get_positionals().any(|a| !a.is_hide_set());
    let mut template = format!("{{about}}\n\n{}: {{usage}}\n", ts!("Uso"));
    if has_subcommands {
        template.push_str(&format!("\n{}:\n{{subcommands}}\n", ts!("Comandi")));
    }
    if has_positionals {
        template.push_str(&format!("\n{}:\n{{positionals}}\n", ts!("Argomenti")));
    }
    template.push_str(&format!("\n{}:\n{{options}}\n", ts!("Opzioni")));
    if root {
        template.push_str(ts!(
            "\nPer i dettagli di un comando: ghswitch <comando> --help\n"
        ));
    }
    let names: Vec<String> = cmd
        .get_subcommands()
        .map(|c| c.get_name().to_string())
        .collect();
    // Le descrizioni sono i commenti `///` qui sopra: si traducono a programma avviato.
    let translated = |t: &clap::builder::StyledStr| lang::text(&t.to_string());
    let about = cmd.get_about().map(translated);
    let long = cmd.get_long_about().map(translated);
    let mut cmd = cmd.mut_args(|arg| {
        let help = arg.get_help().map(translated);
        let long = arg.get_long_help().map(translated);
        let arg = match help {
            Some(help) => arg.help(help),
            None => arg,
        };
        match long {
            Some(long) => arg.long_help(long),
            None => arg,
        }
    });
    if let Some(about) = about {
        cmd = cmd.about(about);
    }
    if let Some(long) = long {
        cmd = cmd.long_about(long);
    }
    let mut cmd = cmd
        .help_template(template)
        .subcommand_value_name(ts!("COMANDO"))
        .disable_help_subcommand(true)
        .disable_help_flag(true)
        .arg(
            Arg::new("help")
                .short('h')
                .long("help")
                .action(ArgAction::Help)
                .help(ts!("Mostra questo aiuto")),
        );
    if root {
        cmd = cmd.disable_version_flag(true).arg(
            Arg::new("version")
                .short('V')
                .long("version")
                .action(ArgAction::Version)
                .help(ts!("Mostra la versione")),
        );
    }
    for name in names {
        cmd = cmd.mut_subcommand(name, |sub| localized(sub, false));
    }
    cmd
}

/// `ghswitch help [comando…]` → `ghswitch [comando…] --help`.
fn help_args(mut args: Vec<std::ffi::OsString>) -> Vec<std::ffi::OsString> {
    if args.get(1).is_some_and(|a| a == "help") {
        args.remove(1);
        args.push("--help".into());
    }
    args
}

/// Il comando `ghswitch` con gli argomenti del processo. Lo usano sia `main.rs` sia l'app, che con
/// degli argomenti si comporta da riga di comando (così git, hook e app sono lo stesso eseguibile).
pub fn main() {
    if std::env::args_os().nth(1).is_some_and(|a| a == "mcp") {
        crate::mcp::prepare();
    }
    let matches =
        localized(Cli::command(), true).get_matches_from(help_args(std::env::args_os().collect()));
    let cli = Cli::from_arg_matches(&matches).unwrap_or_else(|e| e.exit());
    // Una sola volta per processo: le risposte di test sono consumate in ordine.
    let prompter = crate::prompt::prompter();
    let result = match cli.command {
        Command::Setup { yes } => commands::setup::run(yes, prompter.as_ref()),
        Command::Add { name } => commands::add::run(name, prompter.as_ref()),
        Command::List => commands::list::run(),
        Command::Remove { name } => commands::remove::run(&name),
        Command::Default { name } => commands::default::run(&name),
        Command::Use { name, auto } => commands::use_::run(name, auto, prompter.as_ref()),
        Command::Status => commands::status::run(),
        Command::Owner {
            target,
            create,
            public,
        } => commands::owner::run(target, create.then_some(!public), prompter.as_ref()),
        Command::Repos { account, no_local } => commands::repos::run(account, no_local),
        Command::Clone { target, dest } => commands::clone::run(target, dest, prompter.as_ref()),
        Command::Scan { all } => match commands::scan::run(all, prompter.as_ref()) {
            Ok(code) => std::process::exit(code),
            Err(e) => {
                eprintln!("{}", tr!("Errore: {e:#}"));
                std::process::exit(1);
            }
        },
        Command::Doctor { dir, fix } => match commands::doctor::run(dir, fix) {
            Ok(code) => std::process::exit(code),
            Err(e) => {
                eprintln!("{}", tr!("Errore: {e:#}"));
                std::process::exit(1);
            }
        },
        Command::Uninstall => commands::uninstall::run(),
        Command::Credential { op } => commands::credential::run(&op, prompter.as_ref()),
        Command::Hooks {
            action: HooksAction::Install { dir },
        } => commands::hooks::install(dir, prompter.as_ref()),
        Command::Hook { name, args } => {
            match commands::hooks::run_hook(&name, &args, prompter.as_ref()) {
                Ok(code) => std::process::exit(code),
                // Un errore ferma l'operazione (meglio che saltare la garanzia d'identità): dire come uscirne.
                Err(e) => {
                    eprintln!("{}", tr!("Errore: {e:#}"));
                    eprintln!("{}", commands::hooks::bypass_hint(&name));
                    std::process::exit(1);
                }
            }
        }
        Command::SuggestRule { list, pattern, why } => {
            commands::suggest_rule::run(&list, &pattern, &why, prompter.as_ref())
        }
        Command::Mcp => crate::mcp::run(),
        Command::DebugPrompt => commands::debug_prompt::run(prompter.as_ref()),
    };
    if let Err(e) = result {
        eprintln!("{}", tr!("Errore: {e:#}"));
        std::process::exit(1);
    }
}
