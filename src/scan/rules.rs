//! Regole di rilevamento dei segreti e classificazione dei file per percorso.

use super::Kind;
use regex::Regex;
use sha2::{Digest, Sha256};
use std::sync::LazyLock;

/// Id della regola generica (alta entropia): sempre l'ultima della tabella.
pub const GENERIC_ID: &str = "generic";
pub const PRIVATE_KEY_ID: &str = "private-key";

/// Massimo di righe lette per il corpo di una chiave privata (da BEGIN).
const PRIVATE_KEY_MAX_LINES: usize = 200;

/// Soglia di entropia di Shannon (bit per carattere) della regola generica.
const MIN_ENTROPY: f64 = 3.5;

pub struct Rule {
    pub id: &'static str,
    regex: Regex,
    /// Gruppo di cattura che contiene il valore (0 = tutto il match).
    value_group: usize,
}

impl Rule {
    /// Valori trovati su una riga (già filtrati per entropia e segnaposto dove previsto).
    pub fn matches(&self, line: &str) -> Vec<String> {
        let mut out = Vec::new();
        for caps in self.regex.captures_iter(line) {
            let Some(m) = caps.get(self.value_group) else {
                continue;
            };
            let value = m.as_str();
            let ok = match self.id {
                // `sk-ant-…` è già coperta dalla regola `anthropic`.
                "openai" => !value.starts_with("sk-ant-"),
                GENERIC_ID => {
                    !is_placeholder(value)
                        && !is_code_reference(value)
                        && shannon_entropy(value) >= MIN_ENTROPY
                }
                "url-password" => !is_placeholder(value),
                _ => true,
            };
            if ok {
                out.push(value.to_string());
            }
        }
        out
    }
}

/// (id, pattern, gruppo del valore). L'ordine conta: `anthropic` prima di `openai`,
/// `generic` per ultima.
const RULE_TABLE: &[(&str, &str, usize)] = &[
    (
        "github",
        r"(ghp|gho|ghu|ghs|ghr)_[A-Za-z0-9]{36}|github_pat_[A-Za-z0-9_]{60,}",
        0,
    ),
    ("aws", r"AKIA[0-9A-Z]{16}", 0),
    ("anthropic", r"sk-ant-[A-Za-z0-9_\-]{20,}", 0),
    // `\b` iniziale: evita di vedere `sk-` dentro parole come `disk-…` o `risk-…`.
    ("openai", r"\bsk-(proj-)?[A-Za-z0-9_\-]{20,}", 0),
    ("google", r"AIza[0-9A-Za-z_\-]{35}", 0),
    ("stripe", r"(sk|rk)_live_[0-9A-Za-z]{20,}", 0),
    ("slack", r"xox[abprs]-[0-9A-Za-z-]{10,}", 0),
    (PRIVATE_KEY_ID, r"-----BEGIN [A-Z ]*PRIVATE KEY-----", 0),
    // Il valore è la sola password (gruppo 1), non l'intero URL; l'utente può mancare
    // (`redis://:pw@host`).
    (
        "url-password",
        r"[a-z][a-z0-9+.-]*://[^/\s:@]*:([^/\s@]+)@",
        1,
    ),
    (
        GENERIC_ID,
        r#"(?i)(api[_-]?key|secret|token|passw(or)?d)\w*["']?\s*[:=]\s*["']?([^\s"']{12,})"#,
        3,
    ),
];

pub static RULES: LazyLock<Vec<Rule>> = LazyLock::new(|| {
    RULE_TABLE
        .iter()
        .map(|&(id, pattern, value_group)| Rule {
            id,
            regex: Regex::new(pattern).expect("regola di scansione non valida"),
            value_group,
        })
        .collect()
});

/// Segnaposto da non considerare segreti (confronto senza distinguere maiuscole).
pub fn is_placeholder(value: &str) -> bool {
    let v = value.to_lowercase();
    v.contains("xxx")
        || v.contains("changeme")
        || v.contains("your_")
        || v.contains("${")
        || (v.starts_with('<') && v.ends_with('>'))
}

static DOTTED_CHAIN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[A-Za-z_]\w*(\.[A-Za-z_]\w*)+$").unwrap());
static SCREAMING_SNAKE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[A-Z][A-Z0-9]*(_[A-Z0-9]+)+$").unwrap());

/// Riferimenti nel codice (`process.env.X`, `self.get_token()`, `settings.KEY`,
/// `DB_PASSWORD`) che la regola generica non deve prendere per segreti.
pub fn is_code_reference(value: &str) -> bool {
    let v = value.to_lowercase();
    ["process.env", "os.environ", "env.", "settings.", "config."]
        .iter()
        .any(|p| v.starts_with(p))
        || value.contains(['(', ')'])
        || DOTTED_CHAIN.is_match(value)
        || SCREAMING_SNAKE.is_match(value)
}

/// Entropia di Shannon in bit per carattere.
pub fn shannon_entropy(s: &str) -> f64 {
    let mut counts = std::collections::HashMap::new();
    let mut total = 0usize;
    for c in s.chars() {
        *counts.entry(c).or_insert(0usize) += 1;
        total += 1;
    }
    if total == 0 {
        return 0.0;
    }
    let total = total as f64;
    -counts
        .values()
        .map(|&n| {
            let p = n as f64 / total;
            p * p.log2()
        })
        .sum::<f64>()
}

/// Primi 4 + `…` + ultimi 4 caratteri; `****` se il valore ha meno di 12 caratteri.
pub fn mask(value: &str) -> String {
    let chars: Vec<char> = value.chars().collect();
    if chars.len() < 12 {
        return "****".to_string();
    }
    let head: String = chars[..4].iter().collect();
    let tail: String = chars[chars.len() - 4..].iter().collect();
    format!("{head}…{tail}")
}

/// Tipo della chiave dall'intestazione (`-----BEGIN RSA PRIVATE KEY-----` → `RSA PRIVATE KEY`).
pub fn private_key_label(header: &str) -> String {
    header
        .trim_start_matches("-----BEGIN ")
        .trim_end_matches('-')
        .to_string()
}

/// Intestazione + corpo di una chiave privata, da `lines[0]` (la riga BEGIN) fino alla
/// riga END compresa, al massimo `PRIVATE_KEY_MAX_LINES` righe. Senza END: le righe
/// seguenti fino al limite.
pub fn private_key_material(lines: &[&str]) -> String {
    let mut out = String::new();
    for (i, line) in lines.iter().take(PRIVATE_KEY_MAX_LINES).enumerate() {
        out.push_str(line.trim_end());
        out.push('\n');
        if i > 0 && line.contains("-----END ") {
            break;
        }
    }
    out
}

/// SHA-256 esadecimale (minuscolo) del valore.
pub fn fingerprint(value: &str) -> String {
    hex::encode(Sha256::digest(value.as_bytes()))
}

const MIB: u64 = 1024 * 1024;
const REVIEW_MIN_SIZE: u64 = 5 * MIB;
const ASSET_MAX_SIZE: u64 = MIB;

const ENV_TEMPLATES: &[&str] = &[".env.example", ".env.sample", ".env.template"];
const SUSPICIOUS_EXTENSIONS: &[&str] = &["pem", "key", "p12"];
const AI_FILE_NAMES: &[&str] = &[
    "claude.md",
    "claude.local.md",
    "agents.md",
    "gemini.md",
    ".cursorrules",
    ".windsurfrules",
];
const AI_DIRS: &[&str] = &[".claude", ".cursor", "memory"];
const ASSET_DIRS: &[&str] = &["assets", "public", "static", "img", "images", "icons"];
/// Immagini "da sito": sotto 1 MiB, dentro una cartella di asset, non vengono chieste.
const ASSET_IMAGE_EXTENSIONS: &[&str] = &["png", "jpg", "jpeg", "heic", "tif", "tiff"];
const REVIEW_EXTENSIONS: &[&str] = &[
    // documenti
    "pdf", "doc", "docx", "xls", "xlsx", "ppt", "pptx", "pages", "numbers", "key",
    // archivi
    "zip", "rar", "7z", // immagini
    "png", "jpg", "jpeg", "heic", "tif", "tiff", "psd", "ai", "raw", "cr2", "cr3", "nef", "arw",
    "dng", "orf", "raf", "rw2", // video e audio
    "mp4", "mov", "m4v", "avi", "mkv", "wav", "mp3", "m4a", "aif", "aiff", "flac",
    // 3D e file di progetto
    "blend", "prproj", "aep", "c4d", "fbx", "indd", "psb",
];

/// Classifica un file dal solo percorso (separatori `/`, confronto senza maiuscole):
/// `SuspiciousFile`, `AiFile` o `ReviewFile`. Il primo che corrisponde vince, in
/// questo ordine.
pub fn classify_path(path: &str, size: u64) -> Option<Kind> {
    let lower = path.to_lowercase();
    let segments: Vec<&str> = lower.split('/').filter(|s| !s.is_empty()).collect();
    let name = *segments.last()?;
    let dirs = &segments[..segments.len() - 1];
    let ext = name.rsplit_once('.').map(|(_, e)| e);

    if is_suspicious(name, ext) {
        return Some(Kind::SuspiciousFile);
    }
    if is_ai_file(name, dirs) {
        return Some(Kind::AiFile);
    }
    if is_review_file(ext, dirs, size) {
        return Some(Kind::ReviewFile);
    }
    None
}

fn is_suspicious(name: &str, ext: Option<&str>) -> bool {
    if name.starts_with(".env") {
        return !ENV_TEMPLATES.contains(&name);
    }
    name.starts_with("id_rsa")
        || name == "credentials.json"
        || (name.starts_with("service-account") && name.ends_with(".json"))
        || ext.is_some_and(|e| SUSPICIOUS_EXTENSIONS.contains(&e))
}

fn is_ai_file(name: &str, dirs: &[&str]) -> bool {
    AI_FILE_NAMES.contains(&name)
        || name.starts_with(".aider")
        || dirs
            .iter()
            .any(|d| AI_DIRS.contains(d) || d.starts_with(".aider"))
        || (name == "copilot-instructions.md" && dirs.last() == Some(&".github"))
}

fn is_review_file(ext: Option<&str>, dirs: &[&str], size: u64) -> bool {
    let is_asset_image = ext.is_some_and(|e| ASSET_IMAGE_EXTENSIONS.contains(&e))
        && dirs.iter().any(|d| ASSET_DIRS.contains(d))
        && size < ASSET_MAX_SIZE;
    if is_asset_image {
        return false;
    }
    size > REVIEW_MIN_SIZE || ext.is_some_and(|e| REVIEW_EXTENSIONS.contains(&e))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scan::{Finding, Kind, MAX_SCAN_BYTES, scan_content};

    // Valori finti costruiti a pezzi: il sorgente non contiene segreti dall'aspetto vero.
    fn fake_github() -> String {
        format!("{}{}", "ghp_", &"A1b2C3d4E5".repeat(4)[..36])
    }
    fn fake_github_pat() -> String {
        format!("{}{}", "github_pat_", "Q9w8E7r6T5_".repeat(6))
    }
    fn fake_aws() -> String {
        format!("{}{}", "AKIA", "ABCDEFGH01234567")
    }
    fn fake_anthropic() -> String {
        format!("{}{}", "sk-ant-", "api03-Ab1_Cd2-Ef3_Gh4-Ij5")
    }
    fn fake_openai() -> String {
        format!("{}{}", "sk-", "Ab1Cd2Ef3Gh4Ij5Kl6Mn7Op8")
    }
    fn fake_openai_proj() -> String {
        format!("{}{}{}", "sk-", "proj-", "Ab1Cd2Ef3Gh4Ij5Kl6Mn7Op8")
    }
    fn fake_google() -> String {
        format!("{}{}", "AIza", &"A1b2C3d4E5".repeat(4)[..35])
    }
    fn fake_stripe() -> String {
        format!("{}{}", "sk_", "live_A1b2C3d4E5f6G7h8I9j0")
    }
    fn fake_stripe_rk() -> String {
        format!("{}{}", "rk_", "live_A1b2C3d4E5f6G7h8I9j0")
    }
    fn fake_slack() -> String {
        format!("{}{}", "xoxb", "-1234567890-AbCdEfGhIj")
    }
    fn fake_private_key_header() -> String {
        format!("-----BEGIN {} PRIVATE KEY-----", "RSA")
    }
    fn fake_generic_value() -> String {
        format!("{}{}", "aB3kL9mQ", "2xZ7vR4t")
    }

    fn scan(text: &str) -> Vec<Finding> {
        scan_content("src/x.txt", text.as_bytes())
    }

    fn rule_ids(fs: &[Finding]) -> Vec<&'static str> {
        fs.iter()
            .filter_map(|f| match f.kind {
                Kind::Secret(id) => Some(id),
                _ => None,
            })
            .collect()
    }

    fn assert_single(text: &str, id: &str) {
        let fs = scan(text);
        assert_eq!(rule_ids(&fs), vec![id], "per {text:?}: {fs:?}");
    }

    #[test]
    fn positive_per_ogni_regola() {
        assert_single(&format!("token {}", fake_github()), "github");
        assert_single(&format!("x={}", fake_github_pat()), "github");
        assert_single(&format!("id {}", fake_aws()), "aws");
        assert_single(&format!("k {}", fake_anthropic()), "anthropic");
        assert_single(&format!("k {}", fake_openai()), "openai");
        assert_single(&format!("k {}", fake_openai_proj()), "openai");
        assert_single(&format!("k {}", fake_google()), "google");
        assert_single(&format!("k {}", fake_stripe()), "stripe");
        assert_single(&format!("k {}", fake_stripe_rk()), "stripe");
        assert_single(&format!("k {}", fake_slack()), "slack");
        assert_single(&fake_private_key_header(), "private-key");
        assert_single(
            &format!("db = https://user:{}@example.com/x", "s3cr3tPass"),
            "url-password",
        );
        assert_single(
            &format!("api_key = \"{}\"", fake_generic_value()),
            "generic",
        );
        assert_single(&format!("PASSWORD: {}", fake_generic_value()), "generic");
        assert_single(&format!("passwd={}", fake_generic_value()), "generic");
    }

    #[test]
    fn generic_con_suffissi_json_e_variabili_d_ambiente() {
        let v = fake_generic_value();
        assert_single(&format!("{{\"apiKey\": \"{v}\"}}"), "generic");
        assert_single(&format!("{{\"api_key\":\"{v}\"}}"), "generic");
        assert_single(&format!("SECRET_KEY={v}"), "generic");
        assert_single(&format!("AWS_SECRET_ACCESS_KEY={v}"), "generic");
        assert_single(&format!("export GITHUB_TOKEN=\"{v}\""), "generic");
        assert_single(&format!("DB_PASSWORD: {v}"), "generic");
    }

    #[test]
    fn url_password_con_utente_vuoto() {
        assert_single(
            &format!("REDIS_URL=redis://:{}@cache.internal:6379", "s3cr3tPass"),
            "url-password",
        );
    }

    #[test]
    fn generic_ignora_i_riferimenti_nel_codice() {
        for text in [
            "const p = process.env.DB_PASSWORD",
            "password = process.env.DATABASE_PASSWORD",
            "token = self.get_token()",
            "api_key: settings.OPENAI_API_KEY",
            "secret = os.environ[\"SECRET_VALUE\"]",
            "password: config.database.password",
            "token = env.GITHUB_TOKEN_VALUE",
            "api_key = DB_PASSWORD_VALUE",
            "secret = foo.bar.baz_qux",
        ] {
            assert!(scan(text).is_empty(), "{text}: {:?}", scan(text));
        }
        // Un segreto con punti ma che non ha la forma di una catena di identificatori.
        let dotted = format!("{}.{}-{}", "aB3kL9mQ", "2xZ7vR4t", "Wp8Yc1");
        assert!(!is_code_reference(&dotted));
        assert_single(&format!("token = \"{dotted}\""), "generic");
    }

    #[test]
    fn chiavi_private_impronta_su_tutto_il_corpo() {
        let header = fake_private_key_header();
        let end = format!("-----END {} PRIVATE KEY-----", "RSA");
        let key = |body: &str| format!("{header}\n{body}\n{end}\n");
        let a = key(&format!("{}{}", "MIIEowIBAAKCAQEA", "1111111111"));
        let b = key(&format!("{}{}", "MIIEowIBAAKCAQEA", "2222222222"));
        let fa = scan(&a);
        let fb = scan(&b);
        assert_eq!(fa.len(), 1);
        assert_eq!(fa[0].kind, Kind::Secret("private-key"));
        assert_eq!(fa[0].line, Some(1));
        assert_ne!(fa[0].fingerprint, fb[0].fingerprint);
        assert_eq!(fa[0].fingerprint, scan(&a)[0].fingerprint);
        // Dopo l'END non conta: stesso fingerprint con testo diverso in coda.
        assert_eq!(
            fa[0].fingerprint,
            scan(&format!("{a}altro testo\n"))[0].fingerprint
        );
        // Il valore mostrato è solo il tipo di chiave.
        assert_eq!(fa[0].masked.as_deref(), Some("RSA PRIVATE KEY"));
        assert!(!fa[0].masked.as_deref().unwrap().contains("MIIE"));
        // Senza END: intestazione + righe seguenti (fino al limite), senza panic.
        let open = format!("{header}\n{}\n", "AAAA".repeat(10));
        let fo = scan(&open);
        assert_eq!(fo.len(), 1);
        assert_ne!(fo[0].fingerprint, scan(&header)[0].fingerprint);
        let long = format!("{header}\n{}", "riga\n".repeat(500));
        assert_eq!(scan(&long).len(), 1);
        // "PRIVATE KEY" senza tipo
        let plain = scan("-----BEGIN PRIVATE KEY-----");
        assert_eq!(plain[0].masked.as_deref(), Some("PRIVATE KEY"));
    }

    #[test]
    fn anthropic_non_e_anche_openai() {
        let fs = scan(&format!("k {}", fake_anthropic()));
        assert_eq!(rule_ids(&fs), vec!["anthropic"]);
    }

    #[test]
    fn openai_non_scatta_dentro_altre_parole() {
        assert!(scan("see disk-encryption-settings-overview-page").is_empty());
        assert!(scan("risk-assessment-framework-document-v2").is_empty());
    }

    #[test]
    fn negativi() {
        assert!(scan("api_key = \"changeme\"").is_empty());
        assert!(scan("api_key = \"changeme-changeme-changeme\"").is_empty());
        assert!(scan("password: ${DB_PASS}").is_empty());
        assert!(scan("password: ${DATABASE_PASSWORD_VALUE}").is_empty());
        assert!(scan("token = <your-token-goes-here>").is_empty());
        assert!(scan("secret = your_secret_goes_here_ok").is_empty());
        assert!(scan("token = XXXXXXXXXXXXXXXX").is_empty());
        assert!(scan("https://github.com/a/b").is_empty());
        assert!(scan("https://user@github.com/a/b").is_empty());
        assert!(scan("-----BEGIN CERTIFICATE-----").is_empty());
        // valore lungo ma a bassa entropia
        assert!(scan("api_key = \"aaaaaaaaaaaaaaaaaaaa\"").is_empty());
        // valore troppo corto
        assert!(scan("api_key = \"aB3kL9\"").is_empty());
        assert!(scan("let x = 5; // niente di strano qui").is_empty());
    }

    #[test]
    fn generic_non_raddoppia_una_regola_specifica() {
        let fs = scan(&format!("token = {}", fake_github()));
        assert_eq!(rule_ids(&fs), vec!["github"]);
    }

    #[test]
    fn righe_da_uno_e_deduplica() {
        let g = fake_github();
        let fs = scan(&format!("niente\n{g} {g}\n\nx {}\n", fake_aws()));
        assert_eq!(fs.len(), 2, "{fs:?}");
        assert_eq!(fs[0].line, Some(2));
        assert_eq!(fs[0].kind, Kind::Secret("github"));
        assert_eq!(fs[1].line, Some(4));
        assert_eq!(fs[1].kind, Kind::Secret("aws"));
        // stesso valore su righe diverse: due risultati, stessa impronta
        let fs = scan(&format!("{g}\n{g}\n"));
        assert_eq!(fs.len(), 2);
        assert_eq!(fs[0].fingerprint, fs[1].fingerprint);
        // CRLF
        let fs = scan(&format!("a\r\n{g}\r\n"));
        assert_eq!(fs[0].line, Some(2));
    }

    #[test]
    fn mascheramento_e_impronta() {
        let g = fake_github();
        let fs = scan(&g);
        let m = fs[0].masked.as_deref().unwrap();
        assert_eq!(m, format!("{}…{}", &g[..4], &g[g.len() - 4..]));
        assert!(!m.contains(&g));
        let fp = fs[0].fingerprint.as_deref().unwrap();
        assert_eq!(fp.len(), 64);
        assert!(fp.chars().all(|c| c.is_ascii_hexdigit()));
        assert!(!fp.contains(&g));
        assert_eq!(mask("short"), "****");
        assert_eq!(mask("12345678901"), "****");
        assert_eq!(mask("123456789012"), "1234…9012");
        assert_eq!(mask("àèìòùàèìòùàè"), "àèìò…òùàè");
    }

    #[test]
    fn solo_i_secret_hanno_valore() {
        let f = Finding::for_path("a.pem", Kind::SuspiciousFile);
        assert!(f.masked.is_none() && f.fingerprint.is_none() && f.line.is_none());
        let fs = scan_content("a.bin", b"ab\0cd");
        assert_eq!(fs, vec![Finding::for_path("a.bin", Kind::SkippedBinary)]);
    }

    #[test]
    fn binari_e_file_enormi() {
        let fs = scan_content("a.bin", b"abc\0def");
        assert_eq!(fs.len(), 1);
        assert_eq!(fs[0].kind, Kind::SkippedBinary);

        let big = vec![b'a'; MAX_SCAN_BYTES + 1];
        let fs = scan_content("big.txt", &big);
        assert_eq!(fs.len(), 1);
        assert_eq!(fs[0].kind, Kind::SkippedLarge);

        let ok = vec![b'a'; MAX_SCAN_BYTES];
        assert!(scan_content("ok.txt", &ok).is_empty());
    }

    #[test]
    fn utf8_non_valido_non_manda_in_panic() {
        let mut v = b"ciao \xff\xfe ".to_vec();
        v.extend_from_slice(fake_aws().as_bytes());
        let fs = scan_content("x.txt", &v);
        assert_eq!(rule_ids(&fs), vec!["aws"]);
    }

    #[test]
    fn entropia() {
        assert_eq!(shannon_entropy(""), 0.0);
        assert_eq!(shannon_entropy("aaaa"), 0.0);
        assert!((shannon_entropy("abcd") - 2.0).abs() < 1e-9);
    }

    #[test]
    fn classify_sospetti() {
        for p in [
            ".env",
            ".env.local",
            "app/.env.production",
            ".ENV",
            "keys/server.pem",
            "Server.PEM",
            "a/b/tls.key",
            "id_rsa",
            "home/.ssh/id_rsa.pub",
            "cert.p12",
            "credentials.json",
            "cfg/Credentials.JSON",
            "service-account.json",
            "service-account-prod.json",
        ] {
            assert_eq!(classify_path(p, 10), Some(Kind::SuspiciousFile), "{p}");
        }
        for p in [
            ".env.example",
            ".env.sample",
            ".env.template",
            "x/.ENV.Example",
        ] {
            assert_eq!(classify_path(p, 10), None, "{p}");
        }
    }

    #[test]
    fn classify_file_ai() {
        for p in [
            "CLAUDE.md",
            "docs/CLAUDE.md",
            "CLAUDE.local.md",
            "AGENTS.md",
            "gemini.md",
            ".claude/settings.json",
            "sub/.claude/commands/x.md",
            ".cursor/rules/a.mdc",
            ".cursorrules",
            ".windsurfrules",
            ".github/copilot-instructions.md",
            ".aider.conf.yml",
            ".aider.chat.history.md",
            "src/memory/x.md",
            "memory/notes.txt",
        ] {
            assert_eq!(classify_path(p, 10), Some(Kind::AiFile), "{p}");
        }
        for p in [
            "docs/claude.md.bak",
            "src/memoryless/x.md",
            "copilot-instructions.md",
            "README.md",
        ] {
            assert_eq!(classify_path(p, 10), None, "{p}");
        }
    }

    #[test]
    fn classify_da_controllare() {
        let kb = 1024u64;
        let mb = 1024 * kb;
        assert_eq!(
            classify_path("Brief cliente.PDF", 10_000),
            Some(Kind::ReviewFile)
        );
        assert_eq!(classify_path("public/img/logo.png", 50 * kb), None);
        assert_eq!(
            classify_path("public/img/hero.png", 2 * mb),
            Some(Kind::ReviewFile)
        );
        assert_eq!(
            classify_path("foto/IMG_001.HEIC", 10),
            Some(Kind::ReviewFile)
        );
        assert_eq!(classify_path("build.bin", 6 * mb), Some(Kind::ReviewFile));
        assert_eq!(classify_path("build.bin", 5 * mb), None);
        assert_eq!(classify_path("src/main.rs", 10 * kb), None);
        for p in [
            "a.doc",
            "a.docx",
            "a.xls",
            "a.xlsx",
            "a.ppt",
            "a.pptx",
            "a.pages",
            "a.numbers",
            "a.zip",
            "a.rar",
            "a.7z",
            "a.jpg",
            "a.JPEG",
            "a.tif",
            "a.tiff",
            "a.psd",
            "a.ai",
            "a.raw",
            "a.cr2",
            "a.nef",
            "a.mp4",
            "a.mov",
            "a.wav",
            "a.mp3",
            "a.blend",
            "a.prproj",
        ] {
            assert_eq!(classify_path(p, 10), Some(Kind::ReviewFile), "{p}");
        }
        // Gli asset piccoli delle cartelle da sito sono esclusi solo se sono immagini.
        assert_eq!(classify_path("assets/icons/a.png", 10), None);
        assert_eq!(classify_path("static/Photo.JPG", 1024 * kb - 1), None);
        assert_eq!(
            classify_path("static/Photo.JPG", mb),
            Some(Kind::ReviewFile)
        );
        assert_eq!(classify_path("images/a.heic", 10), None);
        assert_eq!(
            classify_path("public/brief.pdf", 10),
            Some(Kind::ReviewFile)
        );
        assert_eq!(classify_path("assets/clip.mp4", 10), Some(Kind::ReviewFile));
        // "assets" deve essere una cartella, non il nome del file
        assert_eq!(classify_path("assets.png", 10), Some(Kind::ReviewFile));
        assert_eq!(classify_path("src/assets/ICONS/a.png", 10), None);
        // Sospetto e AI hanno la precedenza.
        assert_eq!(
            classify_path("secrets/tls.key", 10),
            Some(Kind::SuspiciousFile)
        );
        assert_eq!(classify_path(".claude/shot.png", 10), Some(Kind::AiFile));
        // Nome con spazi e accenti
        assert_eq!(
            classify_path("Documenti/Perché così.docx", 10),
            Some(Kind::ReviewFile)
        );
    }
}
