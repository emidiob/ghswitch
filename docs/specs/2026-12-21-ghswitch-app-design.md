# ghswitch — app con le finestre

Stato: approvato in chat («vai») il 2026-12-21. Estende `2026-12-21-ghswitch-design.md`, che resta valido.

## Perché
Il terminale come unica interfaccia era una scelta di Claude, non dell'utente. Serve un'app per gestire
account, progetti e repo GitHub senza terminale, su macOS ora e su Windows poi.

## Cosa fa
- **Icona nella barra**: ultimo progetto usato (con il suo account e il cambio di account), elenco account,
  «Apri ghswitch», «Esci». «Ultimo progetto usato» = quello con l'attività git più recente: il sistema non
  dice in quale progetto si sta lavorando.
- **Account**: aggiungere (link a GitHub per il token, campo dove incollarlo, verifica, scelta dei
  proprietari), predefinito, sostituire il token, rimuovere, stato del token.
- **Progetti**: ogni progetto con account, motivo e problemi (come `doctor`); cambia account, correggi
  proprietario, correggi email, apri cartella. Ricerca e filtro «solo da sistemare».
- **GitHub**: i repo di tutti gli account, ricerca, dove sono già sul computer, «Scarica» con scelta cartella.
- **Impostazioni**: interruttore «ghswitch attivo» (setup/uninstall), cartelle in cui cercare, avvio al login.
- **Domande di commit e push** in una finestra dell'app quando non c'è un terminale.

## Approcci considerati
- **Tauri (scelto)**: Rust sotto, interfaccia web; riusa la libreria; Mac e Windows.
- SwiftUI: più nativa sul Mac, ma va rifatta per Windows.
- egui/iced: solo Rust, resa grafica e accessibilità inferiori.

## Come (scelte mie)
- `app/src-tauri` usa la libreria `ghswitch`; interfaccia in HTML/CSS/JS senza build e senza dipendenze npm.
- **Un solo eseguibile**: con argomenti si comporta come il comando `ghswitch` (`src/cli.rs`), senza argomenti
  apre l'app. Così git, hook e app sono lo stesso programma e il Portachiavi non richiede consensi separati.
- L'app scrive il proprio percorso in `<config>/app-path`; `bin_path()` lo preferisce se il file esiste. App e
  comando da terminale generano quindi lo stesso blocco in `~/.gitconfig`.
- Le azioni con regole delicate (setup, uninstall, owner, clone, remove) lanciano il comando già collaudato
  con la cartella giusta; le sue domande compaiono nella finestra dell'app (`WindowPrompter`).
- Domande: processo figlio `--ask`, JSON su stdin/stdout. Se la finestra non si apre → finestre di sistema.
- PATH delle app aperte dal Finder: si aggiungono `/opt/homebrew/bin` e `/usr/local/bin`.

## Regole
- Il token va dal campo alla libreria: mai in argomenti, variabili d'ambiente, log o file; il campo si svuota.
- Contenuti remoti nella finestra: nessuno (CSP stretta); i testi da GitHub e dai file si inseriscono come testo.
- `~/.gitconfig` cambia solo con l'interruttore o «Ripara», mai all'avvio.
- L'app si rifiuta di attivarsi se gira da un'immagine disco: il percorso sparirebbe.
- Testi in italiano.

## Fuori
Firma e notarizzazione Apple, aggiornamenti automatici, prova su Windows (manca il computer).

## Passi
1. Libreria: `cli.rs`, `app-path`, `WindowPrompter`, `api.rs` (dati strutturati), aggiunta account in due tempi. Test.
2. App Tauri: comandi, icona nella barra, finestra delle domande.
3. Interfaccia: Account, Progetti, GitHub, Impostazioni, primo avvio.
4. Prova reale in una HOME finta, revisione indipendente, correzioni, installazione in `/Applications`.
