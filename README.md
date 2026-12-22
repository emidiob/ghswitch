# ghswitch

`ghswitch` fa usare a git **l'account GitHub giusto per ogni progetto**, senza che tu debba ricordarti di cambiare account.

Se lavori con più account GitHub (personale, studio, clienti…) succede che un commit esca con l'email sbagliata o che un push parta con il login sbagliato. Con `ghswitch`:

- ogni progetto usa l'account del **proprietario** del repo (per esempio `github.com/devstudio/…` usa l'account "dev");
- i **commit** escono con nome ed email di quell'account;
- il **push e il pull** usano il token di quell'account;
- puoi scegliere un account diverso per un singolo progetto, e la scelta segue il progetto se lo sposti di cartella;
- prima di un commit o di un push controlla che non ci siano segreti (chiavi, token, password) o file da rivedere, e te lo chiede.

Si usa con un'**app con le finestre** (con un'icona nella barra in alto) oppure dal terminale: è lo stesso programma. I controlli su commit e push funzionano anche quando l'app è chiusa. I token restano nel Portachiavi del sistema, mai in chiaro su disco.

## Indice

0. [L'app](#lapp)
1. [Installazione](#installazione)
2. [Primo avvio](#primo-avvio)
3. [Come si usa ogni giorno](#come-si-usa-ogni-giorno)
4. [Tutti i comandi](#tutti-i-comandi)
5. [Il controllo dei segreti](#il-controllo-dei-segreti)
6. [Cosa cambia sul tuo computer e come tornare indietro](#cosa-cambia-sul-tuo-computer-e-come-tornare-indietro)
7. [Limiti da conoscere](#limiti-da-conoscere)
8. [Windows e Linux](#windows-e-linux)
9. [Lingue](#lingue)
10. [Variabili d'ambiente (solo per i test)](#variabili-dambiente-solo-per-i-test)

## L'app

Apri **ghswitch** dalla cartella Applicazioni.

- **Account**: aggiungi i tuoi account GitHub. L'app apre la pagina per creare il token, tu lo incolli e lei lo verifica. «Modifica» cambia nome, firma dei commit e proprietari; i commit già fatti non cambiano. L'account predefinito, usato quando il progetto non ne indica un altro, si sceglie anche in basso a sinistra.
- **Progetti**: i progetti del computer sono raggruppati per account. Il ramo disegnato accanto al nome dice a che punto è ognuno: un punto solo (non è ancora su GitHub), ramo tratteggiato (ci sono modifiche), ramo con la freccia (commit da caricare), ramo completo e pieno (tutto a posto). Se è rosso e spezzato c'è qualcosa da sistemare, con sotto il pulsante per farlo. L'account si cambia dal menu su ogni riga. Accanto c'è il pulsante per il passo successivo: «Commit…», «Push» o «Pull». Aprendo un progetto vedi i file modificati: scegli quali salvare, scrivi due parole e premi «Commit e push» (o «Solo commit»). «Pull» porta qui ciò che è cambiato su GitHub; se tocca le stesse righe che hai cambiato tu, non modifica niente e te lo dice. Il pulsante «+» in alto (Aggiungi progetto) prende una cartella non ancora su GitHub e la collega. Per un progetto che è solo sul computer c'è «Metti su GitHub…»: scegli di chi è, il nome e se è privato o pubblico, l'app crea il repo e carica i commit già fatti. Se nei commit compare un'altra email, aprendo il progetto trovi «Correggi i commit…»: scegli quali email sono tue e l'app mette quella giusta. I commit già su GitHub si correggono solo se lo chiedi con «Correggi anche quelli su GitHub…»: la storia online viene sostituita, e chi ha già una copia del progetto dovrà riscaricarla. Con «Rami…» crei un ramo, passi a un altro, ne unisci uno in quello attuale (o quello attuale in `main`) e li elimini, anche da GitHub; se un'unione tocca le stesse righe l'app rimette tutto com'era, e prima di perdere un commit te lo chiede. «Cambia nome…» rinomina il repo su GitHub, aggiorna il collegamento qui e, se vuoi, rinomina anche la cartella. I progetti collegati al repo di qualcun altro, dove non puoi caricare, stanno in fondo in un gruppo a parte: puoi scaricarne gli aggiornamenti, o premere «Crea un repo tuo…» per continuarli su un repo tuo (quello di partenza resta collegato con il nome `upstream`).
- **GitHub**: i repo di tutti gli account; «Scarica» li mette nella cartella che scegli, già configurati.
- **Impostazioni**: l'interruttore «ghswitch attivo», l'apertura al login, la lingua, le cartelle in cui cercare i progetti e «Togli le AI dagli autori»: toglie dai commit nuovi le firme di Claude, Codex, Copilot e simili (`Co-Authored-By: …`), così su GitHub non compaiono tra gli autori. Per i commit già fatti la stessa scelta è in «Correggi i commit…».

Chiudendo la finestra l'app resta nella barra in alto; per chiuderla del tutto usa «Esci» dal menu dell'icona. Se un commit o un push partono da un programma senza terminale, le domande compaiono in una finestrella di ghswitch.

**Prima di cancellare l'app** spegni «ghswitch attivo» nelle Impostazioni: git la usa per entrare su GitHub. Se la sposti in un'altra cartella, riaprila e premi «Ripara».

### Scaricare l'app

[**Scarica ghswitch per Mac**](../../raw/main/download/ghswitch-mac.zip) (chip Apple: M1 o successivo, macOS 11 o più recente).

Apple non ha verificato quest'app, quindi la prima volta il Mac la blocca:

1. apri lo zip e sposta `ghswitch` in Applicazioni;
2. prova ad aprirla e chiudi l'avviso;
3. vai in Impostazioni di Sistema, «Privacy e sicurezza», e premi «Apri comunque».

Dopo ogni nuova versione il Portachiavi chiede di nuovo il permesso di leggere i token: scegli «Consenti sempre».

### Costruirla

Servono Rust e Node:

```sh
cd app && npx @tauri-apps/cli@2 build
```

Il risultato è `app/src-tauri/target/release/bundle/macos/ghswitch.app`, da copiare in Applicazioni. Va bene sul computer che l'ha costruita. Senza un certificato, dopo ogni nuova versione il Portachiavi chiede di nuovo il permesso di leggere i token. Se hai un certificato «Apple Development» (`security find-identity -v -p codesigning`), usalo per costruirla: basta scegliere «Consenti sempre» una volta per account e il permesso resta.

```sh
cd app && APPLE_SIGNING_IDENTITY="Apple Development: …" npx @tauri-apps/cli@2 build
```

Per rifare lo zip da scaricare (`download/ghswitch-mac.zip`), senza firma personale e senza i percorsi del tuo computer:

```sh
app/pacchetto.sh
```

## Installazione

Questa parte e le successive riguardano il comando da terminale.

Serve [Rust](https://www.rust-lang.org/tools/install) (cargo). Dalla cartella del progetto:

```sh
cargo install --path .
```

Il programma finisce in `~/.cargo/bin/ghswitch`. Controlla che la cartella `~/.cargo/bin` sia nel `PATH`:

```sh
ghswitch --version
```

Tutti i comandi hanno un aiuto in italiano: `ghswitch --help` per l'elenco, `ghswitch <comando> --help` per i dettagli (anche `ghswitch help <comando>`).

## Primo avvio

### 1. Crea un token per ogni account

Per ogni account GitHub ti serve un **token**, cioè una password speciale che dà a `ghswitch` il permesso di fare push e pull a nome di quell'account.

1. Accedi a GitHub con quell'account.
2. Apri questo link, che prepara già tutto: <https://github.com/settings/tokens/new?scopes=repo,read:org&description=ghswitch>
3. Scegli una scadenza e premi **Generate token**.
4. Copia il token (inizia con `ghp_`): GitHub lo mostra una volta sola.

Consigli:

- Usa un token **classic** con i permessi `repo` e `read:org` (il link sopra li seleziona). Un token "fine-grained" vale per un solo proprietario e non va bene se l'account gestisce anche organizzazioni.
- Se l'account fa parte di **organizzazioni con SSO**, il token va autorizzato: nella pagina dei token premi **Configure SSO → Authorize** accanto al token, per ogni organizzazione. Senza questo passaggio GitHub rifiuta il token sui repo di quell'organizzazione.

### 2. Aggiungi gli account

```sh
ghswitch add personale
ghswitch add dev
ghswitch add fm
```

Per ogni account `ghswitch` chiede:

- nome e email da usare nei commit;
- il token (non si vede mentre lo scrivi: incollalo e premi invio);
- quali **proprietari** GitHub gestisce quell'account. Ti propone il tuo utente e le tue organizzazioni; spunta quelle giuste (spazio per spuntare, invio per confermare). Ogni proprietario può appartenere a un solo account.

`ghswitch` controlla il token con GitHub, verifica che appartenga davvero a quell'utente e ti avvisa se mancano i permessi. Il primo account aggiunto diventa quello **predefinito** (usato per i progetti senza un remote GitHub).

Per cambiare il token di un account che esiste già: `ghswitch add <nome>` e incolla quello nuovo.

### 3. Collega git a ghswitch

```sh
ghswitch setup
```

Ti mostra cosa sta per cambiare e chiede conferma. **Prima di toccare qualunque cosa salva una copia** del tuo `~/.gitconfig` in `~/.config/ghswitch/backup/`. Dettagli in [Cosa cambia sul tuo computer](#cosa-cambia-sul-tuo-computer-e-come-tornare-indietro).

Se la config globale ha già un `core.hooksPath` (una cartella di hook per tutti i repo, non di ghswitch), `setup` te lo dice e chiede una conferma a parte (la risposta predefinita è no): dopo `setup` gli script di quella cartella non partono più (quelli in `.git/hooks` dei singoli repo sì). Con `--yes` procede e lo segnala. `ghswitch uninstall` rimette il valore di prima.

Su macOS, dopo ogni `cargo install` il Portachiavi può chiederti di nuovo il permesso di leggere i token di `ghswitch` (il programma è cambiato): scegli **Consenti sempre**.

### 4. Controlla che sia tutto a posto

```sh
ghswitch doctor ~/Desktop
```

`doctor` cerca i repo sotto la cartella indicata (senza argomento: la tua home) e per ognuno dice quale account userà e se c'è qualcosa che non va. Poi, dentro un progetto, `ghswitch status` mostra l'account in uso.

## Come si usa ogni giorno

**Quasi mai.** Dopo il primo avvio `git commit`, `git push` e `git pull` funzionano come sempre e `ghswitch` lavora da solo:

- al **commit** controlla che l'email dell'autore sia quella dell'account giusto; se non lo è, la corregge in questo repo e ti dice di rilanciare il commit. Un commit con l'identità sbagliata non passa in silenzio;
- al **push e pull** dà a git il token dell'account giusto;
- se il proprietario del repo non è associato a nessun account, ti **chiede** quale usare (nel terminale, oppure con una finestra se git è lanciato da un'altra app come VS Code) e si ricorda la risposta per quel repo. Se non può chiederti niente, si ferma e ti dice di lanciare `ghswitch use`;
- prima di commit e push cerca segreti e file da rivedere (vedi [Il controllo dei segreti](#il-controllo-dei-segreti)).

Alcune situazioni comuni:

| Voglio… | Comando |
|---|---|
| Sapere che account usa questo progetto | `ghswitch status` |
| Usare un altro account solo per questo progetto | `ghswitch use fm` (senza nome: scegli da una lista) |
| Tornare alla scelta automatica | `ghswitch use --auto` |
| Correggere il proprietario sbagliato nell'indirizzo del repo | `ghswitch owner devstudio` |
| Vedere tutti i miei repo su GitHub | `ghswitch repos` |
| Scaricare un repo già pronto con l'account giusto | `ghswitch clone devstudio/vetrina` |
| Controllare tutto il computer | `ghswitch doctor` |

## Tutti i comandi

| Comando | Cosa fa |
|---|---|
| `ghswitch setup [--yes]` | Collega git a ghswitch (config globale, credential helper, hook). Salva prima una copia di sicurezza. `--yes` conferma senza chiedere. |
| `ghswitch add [nome]` | Aggiunge un account (nome per i commit, email, token, proprietari). Con il nome di un account esistente ne sostituisce solo il token. |
| `ghswitch list` | Elenca gli account (mai i token). |
| `ghswitch remove <nome>` | Toglie un account e il suo token. |
| `ghswitch default <nome>` | Imposta l'account per i progetti senza remote GitHub. |
| `ghswitch use [nome]` | Sceglie l'account per **questo** progetto. Senza nome mostra una lista. `--auto` toglie la scelta e torna alla regola automatica. |
| `ghswitch status` | Mostra l'account del progetto corrente, perché è stato scelto, e se l'identità dei commit coincide. |
| `ghswitch owner [owner[/repo]]` | Corregge il proprietario del remote `origin` (riscrive l'indirizzo, controlla con GitHub che il repo esista, e se non esiste offre di crearlo, privato). Con `--create owner/repo` lo crea privato senza chiedere (pubblico aggiungendo `--public`); se esiste già, chiede prima di collegarlo. Non tocca la storia e non fa push. |
| `ghswitch repos [--account nome] [--no-local]` | Elenca i repo GitHub di ogni account (o di uno solo), con un segno se hai già una copia sul disco. Con `--no-local` salta la ricerca sul disco: la ricerca può essere lenta e, la prima volta, macOS può chiederti il permesso di accedere a Desktop e Documenti. |
| `ghswitch clone [owner/repo] [cartella]` | Scarica un repo con l'account giusto e lo configura (identità e account) così commit e push funzionano subito. Senza nome mostra la lista dei tuoi repo con ricerca. Senza cartella crea `./<repo>`. |
| `ghswitch scan [--all]` | Cerca segreti e file da rivedere. Di default controlla ciò che è pronto per il commit e i commit non ancora caricati; con `--all` tutti i file del repo. Esce con codice 1 se trova qualcosa. |
| `ghswitch doctor [cartella] [--fix]` | Controlla i repo sotto la cartella (default: la home) e la config globale. Con `--fix` corregge ciò che si può correggere. |
| `ghswitch hooks install [cartella]` | Per i repo con una propria cartella di hook (per esempio husky): ci aggiunge la chiamata a ghswitch. |
| `ghswitch uninstall` | Riporta la config git globale com'era prima di `setup`. |

### Cosa fa `doctor`

Per ogni repo mostra l'account risolto e segnala:

- identità locale (nome/email) diversa da quella dell'account;
- proprietario non associato a nessun account;
- `ghswitch.account` che nomina un account che non esiste più (si sistema con `ghswitch use <account>`);
- remote **SSH** (e suggerisce il comando per convertirlo in HTTPS);
- cartella di hook locale che salta ghswitch (husky e simili);
- uso di Git LFS (`filter=lfs` in `.gitattributes`) senza `git-lfs` installato;
- commit recenti (gli ultimi 50) con l'email di un altro account.

Esce con codice 1 se resta un problema da sistemare.

Con **`--fix`** corregge senza chiedere: l'identità locale dei repo, il blocco ghswitch nella config globale e gli script degli hook. Corregge anche la sezione `[user]` globale, riallineandola all'account predefinito. **Non riscrive mai i commit**: i vecchi commit con un'altra email vengono solo segnalati, e resteranno così.

## Il controllo dei segreti

Al commit e al push `ghswitch` cerca:

- **segreti**: chiavi API e token di GitHub, AWS, OpenAI, Anthropic, Google, Stripe, Slack, chiavi private, indirizzi con la password dentro, assegnazioni sospette tipo `api_key = "…"`;
- **file sospetti per il nome**: `.env` (non `.env.example`), `*.pem`, `*.key`, `id_rsa*`, `credentials.json`…;
- **file per le AI** (`CLAUDE.md`, `AGENTS.md`, `.cursor/`, `.claude/`…), che spesso contengono note interne: te li fa notare quando vengono aggiunti;
- **documenti e media aggiunti per la prima volta** (PDF, documenti Office, immagini, video, archivi, file di progetto) e qualsiasi file sopra i 5 MB. Le immagini piccole (sotto 1 MB) dentro cartelle `assets`, `public`, `static`, `img`, `images` o `icons` non vengono chieste: sono quelle normali di un sito.

Tutto avviene sul tuo computer: nessun contenuto viene mandato a servizi esterni. Per questo il programma **non capisce il contenuto di immagini e PDF**: si limita a farteli notare e decidi tu (con la voce **Apri** puoi guardarli prima).

Chiede solo per ciò che è nuovo: se cambi un file, quello che conteneva già prima non viene riproposto (se però non è ancora su GitHub, lo trova al push).

Se i file sono più di uno fa una domanda sola per i possibili segreti e una sola per gli altri file: puoi rispondere per tutti insieme o scegliere **Decido uno per uno**. Icone, font e altri file binari non fanno domande.

Per un singolo file ti chiede:

- **Pubblica comunque**: passa, e il file viene ricordato in `.ghswitchignore` per non chiedertelo di nuovo;
- **No: togli da git (resta sul disco)**: il file esce da git (resta sul tuo disco) e viene aggiunto a `.gitignore`. Al push, se il file è già in commit locali non caricati, `ghswitch` rifà quei commit senza il file (di solito li riunisce in uno, e te lo dice prima; se tra loro c'è un'unione di rami li rifà uno per uno, con gli stessi messaggi e le stesse date); i commit già pubblicati non si toccano mai. Se una versione precedente del file è già su GitHub te lo dice: se conteneva il segreto, revocalo o cambialo;
- **Annulla, lo correggo io**: ferma l'operazione, per sistemare il file a mano;
- **Ricontrolla**: se nel frattempo hai corretto il file, rifà il controllo e ripropone solo ciò che resta.

Se non può farti la domanda (niente terminale né finestre) ferma l'operazione e spiega perché.

Per saltare il controllo **una volta**: `GHSWITCH_SKIP_SCAN=1 git commit …` (o `git push`). Lo puoi anche lanciare a mano quando vuoi con `ghswitch scan`.

### Il file `.ghswitchignore`

Quando rispondi "Pubblica comunque", `ghswitch` ricorda la scelta nel file `.ghswitchignore` nella cartella del repo. Contiene **solo impronte** (hash SHA-256) dei valori approvati e i percorsi dei file, **mai valori in chiaro**.

Attenzione: in un **repo pubblico non committarlo** se hai approvato una password o un valore **corto o facile da indovinare**: con una lista di tentativi qualcuno potrebbe risalire al valore partendo dalla sua impronta. In quel caso mettilo in `.gitignore`.

## Cosa cambia sul tuo computer e come tornare indietro

`ghswitch setup` modifica **solo** il file `~/.gitconfig` e crea cartelle sotto `~/.config/ghswitch/`:

| Dove | Cosa |
|---|---|
| `~/.gitconfig` | Un blocco tra le righe `# >>> ghswitch` e `# <<< ghswitch`: il credential helper per `github.com`, le regole per scegliere l'identità in base al proprietario, e `core.hooksPath` verso gli hook di ghswitch. Inoltre nome ed email globali diventano quelli dell'account predefinito (te lo dice e te lo chiede prima). |
| `~/.config/ghswitch/accounts.toml` | Gli account: nome, utente, nome/email per i commit, proprietari. **Mai i token.** |
| `~/.config/ghswitch/git/` | Un file con nome ed email per ogni account. |
| `~/.config/ghswitch/hooks/` | Gli script che git lancia al commit, al push e così via. Dopo l'esecuzione di ghswitch lanciano anche gli hook del repo, quindi quelli che hai già continuano a funzionare. |
| `~/.config/ghswitch/backup/` | Le copie di `~/.gitconfig` fatte da `setup`. |
| Portachiavi di sistema | I token, con servizio `ghswitch` e il nome dell'account come chiave. Il login salvato prima da git per github.com non viene cancellato: semplicemente non viene più usato. |

Per usare il binario, `setup` scrive nel git il **percorso assoluto** di `ghswitch`. Se lo sposti o lo reinstalli altrove, rilancia `ghswitch setup` (o `ghswitch doctor --fix`).

Se dopo `setup` scrivi qualcosa con `git config --global` (per esempio `core.editor`), git può metterlo dentro il blocco ghswitch. Non si perde: alla riscrittura successiva del blocco (`add`, `remove`, `default`, `setup`, `doctor --fix`) e con `uninstall` `ghswitch` lo tiene dov'era, appena fuori dal blocco e nello stesso ordine rispetto al resto del file (quindi con lo stesso effetto), e te lo dice.

Se usi Git LFS, `git lfs install` può scrivere "Hook already exists": è innocuo, gli hook di ghswitch lanciano già Git LFS nei repo che lo usano (se `git lfs install` li ha sovrascritti, `ghswitch doctor --fix` li rimette).

### Tornare indietro

```sh
ghswitch uninstall
```

Ripristina `~/.gitconfig` com'era prima di `setup`, dal backup. Se nel frattempo il file è cambiato (hai modificato altro dopo `setup`), toglie **soltanto** il blocco ghswitch e rimette nome ed email originali, lasciando intatto il resto. Non cancella gli account né i token: per quelli usa `ghswitch remove <nome>`.

## Limiti da conoscere

- **Solo `github.com` via HTTPS.** Con i remote SSH (`git@github.com:…`) il token di ghswitch non viene usato (git usa la tua chiave SSH). `ghswitch` li riconosce per scegliere l'identità e `doctor` li segnala suggerendo il comando per passare a HTTPS. GitHub Enterprise e altri host non sono gestiti.
- **GitHub Desktop** e altri programmi che non passano dal comando `git` o dal suo credential helper usano le proprie credenziali: per il push non c'è niente da fare. Il controllo dell'identità al commit vale comunque quando questi programmi fanno girare gli hook di git.
- **Si può saltare il controllo**: `git commit --no-verify` (o `git push --no-verify`) salta tutti gli hook, compreso il controllo dell'identità; `GHSWITCH_SKIP_SCAN=1` salta solo il controllo dei segreti. È voluto.
- **`git rebase` e `git cherry-pick`** non ricontrollano l'identità dei commit che ricreano.
- **Commit già fatti**: `ghswitch` non riscrive mai da solo commit già pubblicati, e `doctor` si limita a segnalare quelli con l'email sbagliata. I commit locali non ancora caricati si riscrivono solo dopo una tua risposta esplicita; quelli già su GitHub solo dall'app, con «Correggi anche quelli su GitHub…». Se nel frattempo qualcuno ha caricato altro, la sostituzione si ferma senza cambiare niente.
- **Il controllo dei segreti non è infallibile**: usa regole note e un controllo sull'entropia. Non capisce immagini e PDF: può solo avvisarti che ci sono.
- **Repo con una propria cartella di hook** (per esempio husky) saltano gli hook globali: `doctor` li segnala e `ghswitch hooks install` li collega.
- **I token non si sincronizzano tra computer**: su ogni computer rilancia `ghswitch add` (i token non devono viaggiare).

## Windows e Linux

**macOS** è la piattaforma provata. Il codice è lo stesso per Windows, ma finora **non è stato provato su Windows**.

### Windows

1. Installa [Rust](https://www.rust-lang.org/tools/install) e [Git per Windows](https://git-scm.com/download/win) (che include la shell `sh` usata dagli hook).
2. Dalla cartella del progetto, in PowerShell:

   ```powershell
   cargo build --release
   ```

   L'eseguibile è `target\release\ghswitch.exe`: copialo in una cartella nel `PATH`, oppure usa `cargo install --path .`.
3. Poi si procede come sopra (`ghswitch add`, `ghswitch setup`). I token vanno nel Gestore credenziali di Windows e la configurazione sta in `%APPDATA%\ghswitch\`.

Se vuoi compilare per Windows da un altro sistema: `rustup target add x86_64-pc-windows-gnu`, poi `cargo build --release --target x86_64-pc-windows-gnu` (serve il linker `mingw-w64`).

### Linux

Non è un obiettivo del progetto: su Linux servirebbe la feature keyring per Secret Service, non attiva in questa build.

## Lingue

`ghswitch` parla italiano e inglese: app, finestre delle domande, menu nella barra e riga di comando. Segue la lingua del computer; per sceglierla tu vai in Impostazioni, «Lingua».

Per aggiungere una lingua basta un file: copia `lang/en.json` in `lang/<codice>.json` (es. `lang/fr.json`), traduci i testi a destra (in `"Italiano"` va il nome della nuova lingua, es. `"Français"`), lascia uguali le parti tra graffe e ricompila. Se manca un testo la compilazione o `cargo test` si fermano e dicono quale.

## Variabili d'ambiente (solo per i test)

In uso normale **non servono**. Servono ai test automatici per non toccare il tuo `~/.gitconfig` né il tuo Portachiavi.

| Variabile | Cosa fa |
|---|---|
| `GHSWITCH_CONFIG_DIR` | Cartella di configurazione al posto di `~/.config/ghswitch` (`%APPDATA%\ghswitch` su Windows). |
| `GHSWITCH_TOKEN_FILE` | Salva i token in questo file JSON **in chiaro** invece che nel Portachiavi. Solo per i test: mai su dati veri. |
| `GHSWITCH_API_URL` | Indirizzo dell'API GitHub (per puntare a un server finto). |
| `GHSWITCH_TEST_ANSWERS` | Risposte alle domande, separate da `;` e consumate in ordine. Per ogni tipo di domanda: scelta → indice (`1`); sì/no → `y` o `n`; testo → il testo; scelta multipla → `all`, indici separati da virgola (`0,2`) o vuoto. |
| `GHSWITCH_LANG` | La lingua (`it`, `en`) al posto di quella scelta nelle impostazioni. |
| `GHSWITCH_BIN` | Percorso del binario da scrivere nella config di git e negli script, al posto di quello in uso. |
| `GHSWITCH_SKIP_SCAN` | Non è solo dei test: con `1` salta il controllo dei segreti per quel comando. |

Anche `GIT_CONFIG_GLOBAL` (variabile di git) viene rispettata come percorso della config globale al posto di `~/.gitconfig`; i test la usano insieme a una `HOME` temporanea e a `GIT_CONFIG_NOSYSTEM=1`.

Per lanciare i test: `cargo test` (il test che usa il Portachiavi vero è marcato `#[ignore]` e non parte da solo: non lanciarlo con `--ignored` se non vuoi toccare il tuo Portachiavi).
