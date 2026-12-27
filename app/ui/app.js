"use strict";
const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;
const main = document.getElementById("main");

/* I testi (nomi di repo, cartelle, errori) entrano sempre come testo, mai come HTML. */
function el(tag, props = {}, ...children) {
  const node = document.createElement(tag);
  for (const [k, v] of Object.entries(props)) {
    if (k === "class") node.className = v;
    else if (/^(aria|data)-/.test(k) || k === "role" || k === "inert") { if (v !== false) node.setAttribute(k, v === true ? "" : v); }
    else if (k === "key") node.dataset.key = v;
    else node[k] = v;
  }
  node.append(...children.flat().filter((c) => c !== null && c !== undefined && c !== false));
  return node;
}
const btn = (text, onclick, kind = "") => el("button", { type: "button", class: `btn ${kind}`, textContent: text, onclick });
const p = (text, cls = "") => el("p", { class: cls, textContent: text });
/* La finestra si sposta trascinando le zone vuote in alto. */
const DRAG = { "data-tauri-drag-region": true };
if (/Mac/.test(navigator.platform)) document.documentElement.classList.add("mac");

/* Icone nitide, griglia 16: tutto ciò che si preme. */
const ICONS = {
  plus: "M8 3v10M3 8h10",
  refresh: "M13 6.5A5.25 5.25 0 1 0 13.2 9M13.25 3.25V6.5H10",
  search: "M7 11.75a4.75 4.75 0 1 0 0-9.5 4.75 4.75 0 0 0 0 9.5M10.5 10.5 14 14",
  chevron: "M6 4l4 4-4 4",
  down: "M4 6l4 4 4-4",
  warning: "M8 2.5 14.25 13.5H1.75zM8 6.75v3M8 11.6v.1",
  check: "M3 8.5l3.25 3.25L13 5",
  lock: "M5.25 7V5.25a2.75 2.75 0 0 1 5.5 0V7M3.75 7h8.5v6.25h-8.5z",
  branch: "M5 5.25v5.5M5 5.25a1.5 1.5 0 1 0 0-3 1.5 1.5 0 0 0 0 3M5 13.75a1.5 1.5 0 1 0 0-3 1.5 1.5 0 0 0 0 3M11 6.75a1.5 1.5 0 1 0 0-3 1.5 1.5 0 0 0 0 3M11 6.75c0 2.5-6 1.25-6 4",
};
/* Icone a pixel: i luoghi (griglia 12) e il ramo che dice a che punto è un progetto (griglia 16). */
const PLACES = {
  folder: "M1 1h4v1h-4zM1 2h1v1h-1zM5 2h1v1h-1zM1 3h1v1h-1zM6 3h5v1h-5zM1 4h1v1h-1zM10 4h1v1h-1zM1 5h1v1h-1zM10 5h1v1h-1zM1 6h1v1h-1zM10 6h1v1h-1zM1 7h1v1h-1zM10 7h1v1h-1zM1 8h1v1h-1zM10 8h1v1h-1zM1 9h10v1h-10z",
  cloud: "M5 1h3v1h-3zM4 2h1v1h-1zM8 2h1v1h-1zM2 3h2v1h-2zM9 3h1v1h-1zM1 4h1v1h-1zM10 4h1v1h-1zM1 5h1v1h-1zM10 5h1v1h-1zM1 6h1v1h-1zM5 6h2v1h-2zM10 6h1v1h-1zM2 7h2v1h-2zM5 7h2v1h-2zM8 7h2v1h-2zM5 8h2v1h-2zM3 9h6v1h-6zM4 10h4v1h-4zM5 11h2v1h-2z",
  person: "M4 1h4v1h-4zM3 2h6v1h-6zM3 3h6v1h-6zM4 4h4v1h-4zM2 6h8v1h-8zM1 7h10v1h-10zM1 8h10v1h-10zM1 9h10v1h-10z",
  sliders: "M3 1h2v1h-2zM3 2h2v1h-2zM1 3h10v1h-10zM3 4h2v1h-2zM7 6h2v1h-2zM1 7h10v1h-10zM7 8h2v1h-2zM7 9h2v1h-2z",
};
Object.assign(PLACES, {
  list: "M1 2h2v2h-2zM4 2h7v2h-7zM1 5h2v2h-2zM4 5h5v2h-5zM1 8h2v2h-2zM4 8h7v2h-7z",
  box: "M1 1h10v1h-10zM1 2h1v1h-1zM10 2h1v1h-1zM1 3h10v1h-10zM2 4h1v6h-1zM9 4h1v6h-1zM2 10h8v1h-8zM4 6h4v1h-4z",
});
const STAGES = {
  local: "M3 3h2v1h-2zM3 4h2v1h-2zM3 7h2v1h-2zM3 8h2v1h-2zM2 11h4v1h-4zM2 12h1v1h-1zM5 12h1v1h-1zM2 13h1v1h-1zM5 13h1v1h-1zM2 14h4v1h-4z",
  changed: "M2 1h4v1h-4zM2 2h1v1h-1zM5 2h1v1h-1zM11 2h2v1h-2zM2 3h1v1h-1zM5 3h1v1h-1zM11 3h2v1h-2zM2 4h4v1h-4zM3 5h2v1h-2zM3 6h2v1h-2zM11 6h2v1h-2zM3 7h2v1h-2zM11 7h2v1h-2zM3 8h2v1h-2zM7 8h2v1h-2zM3 9h2v1h-2zM7 9h2v1h-2zM3 10h2v1h-2zM2 11h4v1h-4zM2 12h1v1h-1zM5 12h1v1h-1zM2 13h1v1h-1zM5 13h1v1h-1zM2 14h4v1h-4z",
  ahead: "M2 1h4v1h-4zM11 1h2v1h-2zM2 2h1v1h-1zM5 2h1v1h-1zM10 2h4v1h-4zM2 3h1v1h-1zM5 3h1v1h-1zM9 3h6v1h-6zM2 4h4v1h-4zM11 4h2v1h-2zM3 5h2v1h-2zM11 5h2v1h-2zM3 6h2v1h-2zM11 6h2v1h-2zM3 7h2v1h-2zM10 7h3v1h-3zM3 8h9v1h-9zM3 9h8v1h-8zM3 10h2v1h-2zM2 11h4v1h-4zM2 12h1v1h-1zM5 12h1v1h-1zM2 13h1v1h-1zM5 13h1v1h-1zM2 14h4v1h-4z",
  synced: "M2 1h4v1h-4zM10 1h4v1h-4zM2 2h4v1h-4zM10 2h4v1h-4zM2 3h4v1h-4zM10 3h4v1h-4zM2 4h4v1h-4zM10 4h4v1h-4zM3 5h2v1h-2zM11 5h2v1h-2zM3 6h2v1h-2zM11 6h2v1h-2zM3 7h2v1h-2zM10 7h3v1h-3zM3 8h9v1h-9zM3 9h8v1h-8zM3 10h2v1h-2zM2 11h4v1h-4zM2 12h4v1h-4zM2 13h4v1h-4zM2 14h4v1h-4z",
  broken: "M2 1h4v1h-4zM9 1h2v1h-2zM13 1h2v1h-2zM2 2h1v1h-1zM5 2h1v1h-1zM10 2h4v1h-4zM2 3h1v1h-1zM5 3h1v1h-1zM11 3h2v1h-2zM2 4h4v1h-4zM10 4h4v1h-4zM3 5h2v1h-2zM9 5h2v1h-2zM13 5h2v1h-2zM3 6h2v1h-2zM3 7h2v1h-2zM3 8h6v1h-6zM3 9h6v1h-6zM3 10h2v1h-2zM2 11h4v1h-4zM2 12h1v1h-1zM5 12h1v1h-1zM2 13h1v1h-1zM5 13h1v1h-1zM2 14h4v1h-4z",
  logo: "M2 1h4v1h-4zM10 1h4v1h-4zM2 2h1v1h-1zM5 2h1v1h-1zM10 2h1v1h-1zM13 2h1v1h-1zM2 3h1v1h-1zM5 3h1v1h-1zM10 3h1v1h-1zM13 3h1v1h-1zM2 4h4v1h-4zM10 4h4v1h-4zM3 5h2v1h-2zM11 5h2v1h-2zM3 6h2v1h-2zM11 6h2v1h-2zM3 7h2v1h-2zM10 7h3v1h-3zM3 8h9v1h-9zM3 9h8v1h-8zM3 10h2v1h-2zM2 11h4v1h-4zM2 12h1v1h-1zM5 12h1v1h-1zM2 13h1v1h-1zM5 13h1v1h-1zM2 14h4v1h-4z",
};
/** Icone decorative: il significato è sempre anche nel testo accanto o nell'etichetta. */
function svg(d, grid, cls) {
  const ns = "http://www.w3.org/2000/svg";
  const node = document.createElementNS(ns, "svg");
  const path = document.createElementNS(ns, "path");
  node.setAttribute("viewBox", `0 0 ${grid} ${grid}`);
  node.setAttribute("class", cls);
  node.setAttribute("aria-hidden", "true");
  path.setAttribute("d", d);
  node.append(path);
  return node;
}
const icon = (name, cls = "") => svg(ICONS[name], 16, `icon ${cls}`);
const place = (name) => svg(PLACES[name], 12, "pixel");
const branch = (name, cls = "") => svg(STAGES[name], 16, `pixel stage ${cls}`);
/** Una pagina senza niente da mostrare: cosa succede e cosa fare. */
const empty = (picture, title, text, ...buttons) => el("div", { class: "empty" }, picture, el("h2", { textContent: title }), text && p(text), buttons.length > 0 && el("div", { class: "row" }, buttons));
const popup = (select) => el("span", { class: "popup" }, select, icon("down"));
const field = (label, input) => el("label", { class: "field" }, el("span", { textContent: label }), input.tagName === "SELECT" ? popup(input) : input);
const searchField = (input) => el("div", { class: "search" }, icon("search"), input);
const isMain = (name) => state.overview.accounts.some((a) => a.name === name && a.is_default);
const avatar = (name, big = "") => el("span", { class: `avatar ${big} ${isMain(name) ? "main" : ""}`, "aria-hidden": "true", textContent: [...(name || "?")][0] });
const refreshButton = (id, busy, onclick) => el("button", { type: "button", class: `btn square ${busy ? "busy" : ""}`, id, title: t("Aggiorna"), "aria-label": t("Aggiorna"), disabled: busy, onclick }, icon("refresh"));
const pageHead = (title, ...tools) => el("div", { class: "head", ...DRAG }, el("h1", { textContent: title, ...DRAG }), tools);

const state = {
  page: "projects",
  overview: { accounts: [], active: false, repairs: [] },
  projects: null, projectsError: null, scanning: false,
  repos: null, reposLoading: false,
  access: new Map(), // "proprietario/nome" → un account può caricarci? (assente: non ancora chiesto)
  tokens: {}, // account → { ok, warnings } | { error }
  open: new Set(), query: "", onlyTrouble: false, repoQuery: "", repoAccount: "",
  adding: false, busy: new Set(),
  activity: null, activityFilter: "ai", backups: null, copying: null,
};

// ------------------------------------------------------------ messaggi

let toastTimer;
function toast(text) {
  const t = document.getElementById("toast");
  t.textContent = text;
  t.classList.add("on");
  clearTimeout(toastTimer);
  toastTimer = setTimeout(() => t.classList.remove("on"), 4000);
}

const dialog = document.getElementById("dialog");
/** Finestra di dialogo. `submit` può essere async: se fallisce l'errore resta nella finestra. */
let lastDialog = Promise.resolve();
function ask(options) {
  lastDialog = lastDialog.then(() => openDialog(options)); // una alla volta
  return lastDialog;
}
function openDialog({ title, body = [], action, danger = false, notice = false, wide = false, submit }) {
  return new Promise((resolve) => {
    const error = p("", "bad text");
    const ok = el("button", { class: `btn primary ${danger ? "danger" : ""}`, textContent: action });
    const cancel = btn(t("Annulla"), () => dialog.close());
    const form = el("form", {
      onsubmit: async (e) => {
        e.preventDefault();
        if (ok.disabled) return;
        ok.disabled = cancel.disabled = true; // da qui non si può più tornare indietro
        error.textContent = "";
        try {
          const result = submit ? await submit() : true;
          dialog.onclose = null;
          dialog.close();
          resolve(result);
        } catch (err) {
          error.textContent = String(err);
          ok.disabled = cancel.disabled = false;
        }
      },
    }, el("h2", { textContent: title }), ...body, error, el("footer", {}, notice ? null : cancel, ok));
    dialog.oncancel = (e) => { if (cancel.disabled) e.preventDefault(); };
    // L'avviso di chiusura arriva in ritardo: se è di quella prima, questa è ancora aperta.
    dialog.onclose = () => { if (!dialog.open) resolve(null); };
    dialog.className = wide ? "wide" : "";
    dialog.replaceChildren(form);
    dialog.showModal();
  });
}
const showError = (err) => ask({ title: t("Non è andata a buon fine"), body: [p(String(err), "text")], action: "OK", notice: true });

/** Esegue un'azione una volta sola per chiave, mostrando l'errore se fallisce. */
async function run(key, work) {
  if (state.busy.has(key)) return undefined;
  state.busy.add(key);
  render();
  try {
    return await work();
  } catch (err) {
    showError(err);
    return undefined;
  } finally {
    state.busy.delete(key);
    render();
  }
}

// ------------------------------------------------------------ dati

async function loadOverview() {
  try { state.overview = await invoke("overview"); } catch (err) { showError(err); }
}

/* Una ricerca iniziata prima di un cambiamento porta dati vecchi: si rifà e quelli si buttano. */
let scanStale = false;
const projectsTouched = () => { if (state.scanning) scanStale = true; };
async function scan() {
  if (state.scanning) { scanStale = true; return; }
  state.scanning = true;
  render();
  do {
    scanStale = false;
    try {
      const list = await invoke("projects");
      if (!scanStale) { state.projects = list; state.projectsError = null; }
    } catch (err) {
      if (!scanStale) state.projectsError = String(err);
    }
  } while (scanStale);
  state.scanning = false;
  render();
  checkAccess();
}

/** Per i progetti di proprietari sconosciuti: sono di altri, o manca solo l'account? Lo sa GitHub. */
async function checkAccess() {
  const todo = [...new Set((state.projects || []).filter((x) => x.foreign).map((x) => x.repo.toLowerCase()))].filter((r) => !state.access.has(r));
  if (!todo.length) return;
  await Promise.all(todo.map(async (repo) => {
    try { state.access.set(repo, await invoke("can_push", { repo })); } catch { /* si richiede alla prossima lettura */ }
  }));
  render();
}
/** Il progetto è collegato al repo di qualcun altro, dove non si può caricare. */
const isOthers = (x) => x.foreign && state.access.get(x.repo.toLowerCase()) === false;

let reposStale = false;
async function loadRepos() {
  if (state.reposLoading) { reposStale = true; return; }
  state.reposLoading = true;
  render();
  do {
    reposStale = false;
    let list;
    try { list = await invoke("github_repos"); } catch (err) { list = { repos: [], errors: [["", String(err)]] }; }
    if (!reposStale) state.repos = list;
  } while (reposStale);
  state.reposLoading = false;
  render();
}

/** Controlla solo i token non ancora controllati: ogni lettura può far chiedere la password al Mac. */
const checking = new Set();
async function checkTokens() {
  const todo = state.overview.accounts.filter(({ name }) => !state.tokens[name] && !checking.has(name));
  await Promise.all(todo.map(async ({ name }) => {
    checking.add(name);
    try { state.tokens[name] = { warnings: await invoke("token_status", { name }) }; }
    catch (err) { state.tokens[name] = { error: String(err) }; }
    checking.delete(name);
    if (state.page === "accounts") render();
  }));
}

/** Rilegge un solo progetto dopo una correzione. */
async function reread(path) {
  projectsTouched();
  const fresh = await invoke("project", { path });
  state.projects = (state.projects || []).map((x) => (x.path === path ? fresh : x));
}

/** Gli account sono cambiati: cambiano anche i progetti. */
async function accountsChanged() {
  await loadOverview();
  state.access.clear();
  state.repos = null;
  if (state.reposLoading || state.page === "github") loadRepos();
  render();
  if (state.overview.accounts.length) scan(); else state.projects = null;
}

// ------------------------------------------------------------ progetti

let day; // «ieri», «2 settimane fa»: dipende dalla lingua
function ago(seconds) {
  if (!seconds) return "";
  const days = Math.round((new Date().setHours(0, 0, 0, 0) - new Date(seconds * 1000).setHours(0, 0, 0, 0)) / 864e5);
  if (days < 7) return day.format(-days, "day");
  if (days < 31) return day.format(-Math.round(days / 7), "week");
  if (days < 365) return day.format(-Math.round(days / 30.4), "month");
  return day.format(-Math.round(days / 365), "year");
}

/* Finché ghswitch è spento le email sbagliate sono normali: lo dice già l'avviso «non è attivo». */
const findingsOf = (x) => (isOthers(x) ? [] : x.findings.filter((f) => state.overview.active || f.code !== "identity"));
const inTrouble = (x) => findingsOf(x).some((f) => f.severity === "problem");
const ownerOf = (x) => (x.repo ? x.repo.split("/")[0] : null);

/* Con un menu aperto non si ridisegna: sparirebbe da sotto il cursore. */
let choosing = false, renderLater = false;
function chosen() {
  choosing = false;
  if (renderLater) setTimeout(render);
}

function accountSelect(value, label, onchange, extra = []) {
  const select = el("select", { "aria-label": label, onchange: () => { choosing = false; onchange(select.value); },
    onmousedown: () => { choosing = true; }, onblur: chosen, onkeydown: chosen },
    extra.map(([v, t]) => el("option", { value: v, textContent: t })),
    state.overview.accounts.map((a) => el("option", { value: a.name, textContent: a.name })));
  select.value = value;
  return select;
}

const projectAction = (x, work, done) => run(x.path, async () => {
  const result = await work();
  if (result === false) { toast(t("Annullato, non è cambiato niente")); return; }
  await reread(x.path);
  toast(done);
});

function useAccount(x, name) {
  projectAction(x, () => invoke("set_project_account", { path: x.path, account: name || null }),
    name ? t("{project} ora usa {name}", { project: x.name, name }) : t("{project} torna alla scelta automatica", { project: x.name }));
}

async function assignOwner(owner) {
  const select = accountSelect(state.overview.accounts[0].name, t("Account"), () => {});
  const done = await ask({
    title: t("A quale account vanno i progetti di {owner}?", { owner }),
    body: [p(t("Varrà per tutti i progetti di {owner}, anche quelli futuri.", { owner }), "soft"), field(t("Account"), select)],
    action: t("Assegna"),
    submit: () => invoke("assign_owner", { account: select.value, owner }).then(() => true).finally(accountsChanged),
  });
  if (done) { toast(t("I progetti di {owner} ora usano {account}", { owner, account: select.value })); }
}

async function changeOwner(x) {
  const owners = state.overview.accounts.flatMap((a) => a.owners.map((o) => [o, a.name]));
  if (!owners.length) { showError(t("Nessun account ha dei proprietari GitHub. Aggiungi un account e scegli i suoi proprietari.")); return; }
  const select = el("select", {}, owners.map(([o, a]) => el("option", { value: o, textContent: t("{owner} (account {account})", { owner: o, account: a }) })));
  const current = owners.find(([o]) => o.toLowerCase() === (ownerOf(x) || "").toLowerCase());
  if (current) select.value = current[0];
  const repo = el("input", { type: "text", value: x.repo.split("/")[1], spellcheck: false, required: true });
  const done = await ask({
    title: t("Dove va pubblicato {project}?", { project: x.name }),
    body: [
      p(t("Adesso: {repo}", { repo: x.repo }), "soft text"),
      field(t("Proprietario"), select), field(t("Nome su GitHub"), repo),
      p(t("Se su GitHub non esiste ancora ti chiedo se crearlo, privato. I file e i commit non cambiano."), "soft"),
    ],
    action: t("Cambia proprietario"),
    submit: async () => [await invoke("change_owner", { path: x.path, target: `${select.value}/${repo.value.trim()}` })],
  });
  if (!done) return;
  await reread(x.path);
  render();
  toast(done[0] ? t("{project} ora è di {account}", { project: x.name, account: select.value }) : t("Annullato, non è cambiato niente"));
}

const canRename = (r) => state.overview.accounts.some((a) => a.owners.some((o) => o.toLowerCase() === r.full_name.split("/")[0].toLowerCase()));

/** Cambia nome a un repo su GitHub; `x` è il suo progetto su questo computer, se c'è. */
async function renameRepo(repo, x) {
  const [owner, old] = repo.split("/");
  const name = el("input", { type: "text", value: old, autocomplete: "off", spellcheck: false, required: true, pattern: "[A-Za-z0-9._\\-]+", title: t("Solo lettere, numeri, trattini e punti, senza spazi") });
  const folder = el("input", { type: "checkbox" });
  const address = p("", "soft text");
  const show = () => { address.textContent = t("Indirizzo: github.com/{owner}/{name}", { owner, name: name.value.trim() || "…" }); };
  name.oninput = show;
  show();
  const done = await ask({
    title: t("Cambia nome a {repo}", { repo: old }),
    body: [
      field(t("Nome nuovo"), name), address,
      p(t("I vecchi link portano da soli al nome nuovo, finché non crei un altro repo con il nome di prima."), "soft"),
      x && el("label", { class: "check" }, folder, el("span", { textContent: t("Cambia nome anche alla cartella «{folder}» su questo computer. Prima chiudi i programmi che la usano.", { folder: x.name }) })),
    ].filter(Boolean),
    action: t("Cambia nome"),
    submit: async () => ({ full: await invoke("rename_repo", { repo, name: name.value.trim() }) }),
  });
  if (!done) return;
  const short = done.full.split("/")[1];
  if (x && folder.checked) {
    try { await invoke("rename_folder", { path: x.path, name: short }); }
    catch (err) { showError(t("Il repo ha il nome nuovo, ma la cartella no. {error}", { error: err })); }
  }
  toast(t("{old} ora si chiama {name}", { old, name: short }));
  projectsTouched();
  if (state.repos) loadRepos();
  scan();
}

/** Le impostazioni di un repo su GitHub. Ogni cosa si cambia da sola, con la sua conferma. */
async function manageRepo(repo, x) {
  let d = null;
  await run(`manage:${repo}`, async () => { d = await invoke("repo_details", { repo }); });
  if (!d) return;
  const again = () => manageRepo(repo, x);
  const act = (text, work, look = "") => btn(text, () => { dialog.close(); work(); }, look);
  const line = (title, text, control) => el("div", { class: "setting" }, el("div", {}, el("h2", { textContent: title }), p(text, "soft text")), control);
  const change = async (edit, done) => {
    await invoke("edit_repo", { repo, edit });
    toast(done);
    if (state.repos) loadRepos();
    return true;
  };
  const confirm = (options, edit, done) => ask({ ...options, submit: () => change(edit, done) }).then(again);
  const ROLES = { read: t("può leggere"), pull: t("può leggere"), write: t("può modificare"), push: t("può modificare"), admin: t("può fare tutto") };
  if (!d.admin) {
    await ask({
      title: repo, action: "OK", notice: true,
      body: [p(t("Il tuo account può lavorare su questo repo ma non cambiarne le impostazioni: lo fa chi lo amministra."), "text"), act(t("Togli dall'elenco"), () => hideRepo(repo))],
    });
    return;
  }
  const remove = (login, work, done) => ask({
    title: t("Togli {login}", { login }), body: [p(t("Non potrà più lavorare su {repo}. Le copie che ha già scaricato restano sue.", { repo }), "text")],
    action: t("Togli"), danger: true, submit: async () => { await work(); toast(done); return true; },
  }).then(again);
  await ask({
    title: repo, wide: true, action: t("Chiudi"), notice: true,
    body: [
      el("div", { class: "group" },
        line(t("Descrizione"), d.description || t("Nessuna"), act(t("Cambia…"), async () => {
          const box = el("input", { type: "text", value: d.description, maxLength: 350 });
          await ask({ title: t("Descrizione di {repo}", { repo }), body: [field(t("Descrizione"), box)], action: t("Salva"), submit: () => change({ description: box.value.trim() }, t("Descrizione salvata")) });
          again();
        })),
        line(t("Chi lo vede"), d.private ? t("Privato: solo tu e chi inviti") : t("Pubblico: lo vedono tutti"), !d.archived && (d.private
          ? act(t("Rendi pubblico…"), () => confirm({
            title: t("Rendi pubblico {repo}", { repo }), action: t("Rendi pubblico"), danger: true,
            body: [p(t("Chiunque potrà vedere e scaricare i file di adesso, tutti i commit passati e i nomi e le email di chi li ha fatti."), "warn"), p(t("Puoi tornare a privato, ma chi l'ha già scaricato ne tiene la copia."), "text")],
          }, { private: false }, t("{repo} ora è pubblico", { repo })))
          : act(t("Rendi privato…"), () => confirm({
            title: t("Rendi privato {repo}", { repo }), action: t("Rendi privato"),
            body: [p(t("Lo vedranno solo le persone invitate. I link per scaricarlo non funzioneranno più per gli altri, e stelle e osservatori si perdono."), "text")],
          }, { private: true }, t("{repo} ora è privato", { repo }))))),
        line(t("Nome"), repo.split("/")[1], !d.archived && act(t("Cambia nome…"), () => renameRepo(repo, x)))),
      el("div", { class: "group" },
        line(t("Persone"), d.people.length || d.invites.length ? t("Chi può lavorarci oltre al proprietario") : t("Per ora ci lavori solo tu"), !d.archived && act(t("Invita…"), () => invitePerson(repo).then(again))),
        d.people.map((q) => el("div", { class: "folder" }, avatar(q.login), el("span", { class: "grow", textContent: `${q.login}, ${ROLES[q.role_name] || q.role_name}` }),
          act(t("Togli"), () => remove(q.login, () => invoke("remove_person", { repo, login: q.login }), t("{login} non può più lavorarci", { login: q.login }))))),
        d.invites.map((i) => el("div", { class: "folder" }, avatar(i.invitee?.login || "?"), el("span", { class: "grow", textContent: t("{login}, invito non ancora accettato", { login: i.invitee?.login || t("Invito via email") }) }),
          act(t("Annulla invito"), async () => { await run(`manage:${repo}`, () => invoke("cancel_invite", { repo, id: i.id })); again(); })))),
      el("div", { class: "group" },
        line(d.archived ? t("Archiviato") : t("Archivia"), t("Un repo archiviato si può solo leggere: resta dov'è, ma nessuno può caricarci. Si può riaprire."), d.archived
          ? act(t("Riapri"), async () => { await run(`manage:${repo}`, () => change({ archived: false }, t("{repo} è di nuovo aperto", { repo }))); again(); })
          : act(t("Archivia…"), () => confirm({ title: t("Archivia {repo}", { repo }), action: t("Archivia"), body: [p(t("Si potrà solo leggere, finché non lo riapri."), "text")] }, { archived: true }, t("{repo} archiviato", { repo })))),
        line(t("Togli dall'elenco"), t("Non lo mostro più tra i repo di GitHub. Non elimina niente."), act(t("Togli"), () => hideRepo(repo))),
        line(t("Elimina"), d.can_delete ? t("Sparisce da GitHub con tutta la sua storia. La copia su questo computer resta.") : t("Il tuo token non può eliminare i repo, per sicurezza: si fa da GitHub, in fondo alle impostazioni del repo."), d.can_delete
          ? act(t("Elimina…"), () => deleteRepo(repo), "danger")
          : btn(t("Apri le impostazioni"), () => invoke("open_github", { page: `${repo}/settings` }).catch(showError)))),
    ],
  });
}

async function invitePerson(repo) {
  const login = el("input", { type: "text", autocomplete: "off", spellcheck: false, required: true, placeholder: t("es. mariorossi") });
  const can = el("select", {}, el("option", { value: "write", textContent: t("Può modificare") }), el("option", { value: "read", textContent: t("Può solo leggere") }));
  const done = await ask({
    title: t("Invita qualcuno in {repo}", { repo }),
    body: [field(t("Nome utente GitHub"), login), field(t("Cosa può fare"), popup(can)), p(t("Riceve un'email da GitHub e può entrare quando accetta. Nei repo personali chi è invitato può sempre anche modificare."), "soft")],
    action: t("Manda l'invito"),
    submit: async () => ({ sent: await invoke("invite", { repo, login: login.value, write: can.value === "write" }) }),
  });
  if (done) toast(done.sent ? t("Invito mandato a {login}", { login: login.value.trim() }) : t("{login} può già lavorarci", { login: login.value.trim() }));
}

/** Toglie dall'elenco un progetto o, con `repo`, un repo di GitHub. Si rimette da Impostazioni. */
async function hideProject(x) {
  const done = await ask({
    title: t("Togli {name} dall'elenco", { name: x.name }), action: t("Togli dall'elenco"),
    body: [p(t("Sparisce solo da questo elenco: la cartella resta dov'è, il repo su GitHub anche, e git continua a usare l'account giusto. Lo rimetti quando vuoi da Impostazioni."), "text")],
    submit: () => invoke("hide_project", { path: x.path, hidden: true }).then(() => true),
  });
  if (!done) return;
  state.projects = state.projects.filter((o) => o.path !== x.path);
  state.open.delete(x.path);
  toast(t("{name} tolto dall'elenco", { name: x.name }));
  render();
}
async function hideRepo(repo) {
  await run(`manage:${repo}`, async () => {
    await invoke("hide_repo", { repo, hidden: true });
    await loadSettings();
    toast(t("{name} tolto dall'elenco. Lo rimetti da Impostazioni.", { name: repo }));
  });
}

async function deleteRepo(repo) {
  const name = repo.split("/")[1];
  const typed = el("input", { type: "text", autocomplete: "off", spellcheck: false, required: true });
  const done = await ask({
    title: t("Elimina {repo} da GitHub", { repo }), danger: true, action: t("Elimina per sempre"),
    body: [p(t("Spariscono da GitHub i file, tutti i commit, le segnalazioni e le impostazioni. Da qui non si può tornare indietro. La copia su questo computer, se c'è, resta."), "warn"), field(t("Per confermare scrivi {name}", { name }), typed)],
    submit: async () => { await invoke("delete_repo", { repo, typed: typed.value }); return true; },
  });
  if (!done) return;
  toast(t("{repo} eliminato da GitHub", { repo }));
  loadRepos();
}

/** I campi per un repo nuovo: di chi è, come si chiama, chi lo vede. */
function repoFields(account, name) {
  const owners = state.overview.accounts.flatMap((a) => a.owners.map((o) => ({ owner: o, account: a.name, own: o.toLowerCase() === a.login.toLowerCase() })));
  if (!owners.length) { showError(t("Nessun account ha dei proprietari GitHub. Aggiungi un account e scegli i suoi proprietari.")); return null; }
  const owner = el("select", {}, owners.map((o) => el("option", { value: o.owner, textContent: o.owner === o.account ? o.owner : t("{owner} (account {account})", { owner: o.owner, account: o.account }) })));
  const mine = owners.filter((o) => o.account === account);
  owner.value = (mine.find((o) => o.own) || mine[0] || owners[0]).owner;
  const repo = el("input", { type: "text", value: name, placeholder: t("es. sito-cliente"), autocomplete: "off", spellcheck: false, required: true, pattern: "[A-Za-z0-9._\\-]+", title: t("Solo lettere, numeri, trattini e punti, senza spazi") });
  const who = el("select", {}, el("option", { value: "private", textContent: t("Privato: solo tu e chi inviti") }), el("option", { value: "public", textContent: t("Pubblico: lo vedono tutti") }));
  const address = p("", "soft text");
  const show = () => { address.textContent = t("Indirizzo: github.com/{owner}/{name}", { owner: owner.value, name: repo.value.trim() || "…" }); };
  owner.onchange = repo.oninput = show;
  show();
  return {
    rows: [field(t("Di chi è"), owner), field(t("Nome del repo"), repo), address, field(t("Chi lo vede"), who)],
    get: () => ({ owner: owner.value, name: repo.value.trim(), private: who.value === "private" }),
  };
}

/** Un progetto che non è ancora su GitHub: crea il repo, lo collega e carica i commit. */
async function publish(x) {
  const fields = repoFields(x.account, x.name.replace(/[^\w.-]+/g, "-"));
  if (!fields) return;
  const w = x.work;
  const canPush = state.overview.active && w?.branch && w.ahead > 0;
  const upload = el("input", { type: "checkbox", checked: true });
  const files = w?.changes.filter((c) => c.kind !== "nested").length || 0;
  const done = await ask({
    title: t("Metti {project} su GitHub", { project: x.name }),
    body: [
      ...fields.rows,
      canPush && el("label", { class: "check" }, upload, el("span", { textContent: w.ahead === 1 ? t("Carica subito il commit già fatto") : t("Carica subito i {n} commit già fatti", { n: w.ahead }) })),
      files > 0 && p(count(files, t("file modificato non è ancora in un commit. Subito dopo ti faccio scrivere il commit."), t("file modificati non sono ancora in un commit. Subito dopo ti faccio scrivere il commit.")), "soft"),
    ].filter(Boolean),
    action: canPush ? t("Crea e carica") : t("Crea repo"),
    submit: async () => {
      const r = fields.get();
      return { created: await invoke("create_repo", { path: x.path, target: `${r.owner}/${r.name}`, private: r.private }) };
    },
  });
  if (!done) return;
  if (!done.created) { toast(t("Annullato, non è cambiato niente")); return; }
  if (state.repos) loadRepos();
  let sent = false;
  await gitWork(x, async () => {
    if (!canPush || !upload.checked) return;
    try { await send(x); sent = true; }
    catch (err) { throw t("Il progetto è collegato a GitHub, ma i commit non sono stati caricati. Quando vuoi riprova con «Push». {error}", { error: err }); }
  });
  toast(sent ? t("{project} è su GitHub", { project: x.name }) : t("{project} è collegato a GitHub", { project: x.name }));
  if (files && state.overview.active && w.branch) {
    state.open.add(x.path);
    render();
    draftOf(x).box.focus();
  }
}

/** Un progetto collegato al repo di altri: ne crea uno tuo e ci carica tutto. */
async function makeMine(x) {
  const fields = repoFields(x.account, x.repo.split("/")[1]);
  if (!fields) return;
  const full = await ask({
    title: t("Crea un repo tuo per {project}", { project: x.name }),
    body: [
      p(t("Adesso il progetto è collegato a {repo}, che non è di un tuo account. Lo collego a un repo nuovo e ci carico tutto, con le tue modifiche.", { repo: x.repo }), "text"),
      ...fields.rows,
      p(t("Il lavoro degli altri resta firmato da loro. Se il progetto ha una licenza, lascia il suo file dov'è."), "soft"),
    ],
    action: t("Crea e carica"),
    submit: () => { const r = fields.get(); return invoke("make_mine", { path: x.path, owner: r.owner, name: r.name, private: r.private }); },
  });
  if (!full) return;
  if (state.repos) loadRepos();
  let sent = false;
  await gitWork(x, async () => {
    if (!state.overview.active || !x.work?.branch) return;
    try { await send(x); sent = true; }
    catch (err) { throw t("Il progetto ora è collegato a {repo}, ma i commit non sono stati caricati. Quando vuoi riprova con «Push». {error}", { repo: full, error: err }); }
  });
  toast(sent ? t("{project} ora è su {repo}", { project: x.name, repo: full }) : t("{project} è collegato a {repo}", { project: x.name, repo: full }));
}

/** Mette l'email giusta nei commit già fatti che non sono ancora su GitHub. */
async function fixHistory(x, online = false) {
  let found = null;
  await run(x.path, async () => { found = await invoke("old_emails", { path: x.path, online }); });
  if (!found) return;
  const more = !online && (found.published > 0 || found.published_signed > 0);
  const published = more && p([
    found.published > 0 && count(found.published, t("commit con un'altra email è già su GitHub."), t("commit con un'altra email sono già su GitHub.")),
    found.published_signed > 0 && count(found.published_signed, t("commit firmato anche da un'AI è già su GitHub."), t("commit firmati anche da un'AI sono già su GitHub.")),
  ].filter(Boolean).join(" "), "soft");
  if (!found.emails.length && !found.signed) {
    const go = await ask({ title: more ? t("I commit da correggere sono già su GitHub") : t("Niente da correggere"),
      body: [more ? p(`${published.textContent} ${t("Si possono correggere, ma bisogna sostituire la storia online: nel prossimo passo ti spiego cosa comporta e scegli tu.")}`)
        : p(t("Tutti i commit hanno già l'email giusta e nessuna firma di AI."))],
      action: more ? t("Continua") : "OK", notice: !more });
    if (go && more) fixHistory(x, true);
    return;
  }
  const rows = found.emails.map((e) => {
    const box = el("input", { type: "checkbox", checked: e.mine });
    return { box, email: e.email, row: el("label", { class: "check" }, box, el("span", { class: "text", textContent: `${e.name} <${e.email}>, ${e.count === 1 ? t("1 commit") : t("{n} commit", { n: e.count })}` })) };
  });
  const sign = el("input", { type: "checkbox", checked: found.signed > 0 });
  const done = await ask({
    title: online ? t("Sostituisci i commit di {project} su GitHub", { project: x.name }) : t("Correggi i commit di {project}", { project: x.name }),
    body: [
      p(online ? t("Le correzioni valgono qui e su GitHub. File e date non cambiano.") : t("File e date non cambiano."), "text"),
      online && p(t("Chi ha già una copia del progetto dovrà riscaricarla, anche tu sugli altri computer. Se ci lavori con altre persone, avvisale prima."), "warn"),
      rows.length > 0 && el("fieldset", {}, el("legend", { class: "text", textContent: t("Quali email sostituisco con {email}?", { email: found.expected }) }), rows.map((r) => r.row)),
      rows.length > 0 && p(t("Lascia fuori quelle di altre persone."), "soft"),
      found.signed > 0 && el("label", { class: "check" }, sign, el("span", { textContent: `${t("Togli le firme di Claude, Codex e altre AI")} (${found.signed === 1 ? t("1 commit") : t("{n} commit", { n: found.signed })})` })),
      published,
      more && btn(t("Correggi anche quelli su GitHub…"), () => { dialog.close(); fixHistory(x, true); }),
    ].filter(Boolean),
    action: online ? t("Sostituisci su GitHub") : t("Correggi"), danger: online,
    submit: async () => {
      const emails = rows.filter((r) => r.box.checked).map((r) => r.email);
      if (!emails.length && !sign.checked) throw t("Scegli almeno una correzione.");
      return invoke("fix_old_emails", { path: x.path, emails, signatures: sign.checked, online });
    },
  });
  if (!done) return;
  await reread(x.path);
  render();
  toast(online ? count(done.commits, t("commit corretto, anche su GitHub"), t("commit corretti, anche su GitHub")) : count(done.commits, t("commit corretto"), t("commit corretti")));
  if (done.tags) showError([
    count(done.tags, t("etichetta (tag) indica ancora il commit di prima, non corretto."), t("etichette (tag) indicano ancora i commit di prima, non corretti.")),
    !online && t("Finché non le carichi, su GitHub non si vede."),
  ].filter(Boolean).join(" "));
}

/** La correzione proposta per ogni tipo di problema. */
function remedy(x, code) {
  const act = (text, cmd, done) => btn(text, () => projectAction(x, () => invoke(cmd, { path: x.path }), done));
  switch (code) {
    case "identity": return act(t("Correggi email"), "fix_identity", t("Email corretta in {project}", { project: x.name }));
    case "history": return x.work?.branch && btn(t("Correggi i commit…"), () => fixHistory(x));
    case "ssh": return act(t("Passa a HTTPS"), "use_https", t("{project} ora usa HTTPS", { project: x.name }));
    case "hooks_path": return act(t("Aggiungi i controlli"), "install_hooks", t("Controlli aggiunti a {project}", { project: x.name }));
    case "unknown_owner": return btn(t("Assegna a un account"), () => assignOwner(ownerOf(x)));
    case "pin_missing": return btn(t("Scegli in automatico"), () => useAccount(x, ""));
    default: return null;
  }
}

// ------------------------------------------------------------ commit e caricamento

const count = (n, one, many) => `${n} ${n === 1 ? one : many}`;
const KINDS = () => ({ new: t("nuovo"), changed: t("modificato"), deleted: t("eliminato"), conflict: t("in conflitto"), removed: t("tolto da git"), folder: t("ora è una cartella"), submodule: t("progetto collegato"), nested: t("altro progetto, non incluso") });

/** Ciò che si sta scrivendo per il prossimo commit: resta anche quando la pagina si ridisegna. */
const drafts = new Map();
function draftOf(x) {
  if (!drafts.has(x.path)) {
    const box = el("textarea", { "aria-label": t("Cosa hai cambiato in {project}", { project: x.name }), placeholder: t("Cosa hai cambiato?") });
    drafts.set(x.path, { box, off: new Set(), on: new Set() });
  }
  return drafts.get(x.path);
}

/** I progetti dentro il progetto non si prendono da soli: quelli collegati solo se scelti, gli altri mai. */
const isPicked = (draft, c) => c.kind !== "nested" && (c.kind === "submodule" ? draft.on.has(c.path) : !draft.off.has(c.path));

/** Esegue un'operazione git e, comunque vada, rilegge il progetto. */
const gitWork = (x, work) => run(x.path, async () => {
  try { await work(); } finally { await reread(x.path); }
});

function commit(x, upload) {
  const draft = draftOf(x);
  const files = x.work.changes.filter((c) => isPicked(draft, c)).map((c) => c.path);
  return gitWork(x, async () => {
    await invoke("commit", { path: x.path, message: draft.box.value, files });
    draft.box.value = ""; // ciò che era stato escluso resta escluso
    if (!upload) { toast(t("Commit fatto in {project}", { project: x.name })); return; }
    try { await send(x); }
    catch (err) { throw t("Il commit è fatto, ma non è stato caricato. {error}", { error: err }); }
    toast(t("{project}: commit fatto e caricato", { project: x.name }));
  });
}
/** Carica. Se durante il controllo hai tolto dei file, alla fine dice quali e come tornare indietro. */
async function send(x) {
  const notes = await invoke("push", { path: x.path });
  if (notes) ask({ title: t("Caricato senza i file tolti"), body: [p(notes, "text")], action: "OK", notice: true });
}
const push = (x) => gitWork(x, async () => { await send(x); toast(t("{project}: commit caricati", { project: x.name })); });
const pull = (x) => join(x, "pull", {}, (n) => (n ? `${x.name}: ${count(n, t("commit scaricato"), t("commit scaricati"))}` : t("{project} è già aggiornato", { project: x.name })));

/** Un'unione. Se due parti hanno cambiato le stesse righe chiede se scegliere adesso cosa tenere. */
async function join(x, cmd, args, done) {
  let out = null;
  await gitWork(x, async () => { out = await invoke(cmd, { path: x.path, keep: false, ...args }); });
  if (!out) return;
  if (!out.conflict) { toast(done(out.commits)); return; }
  const [text, files] = out.conflict;
  const go = await ask({
    title: t("Le stesse righe sono cambiate da due parti"),
    body: [p(text, "text"), p(files === 1 ? t("C'è 1 file su cui decidere. Puoi annullare in qualunque momento.") : t("Ci sono {n} file su cui decidere. Puoi annullare in qualunque momento.", { n: files }), "soft")],
    action: t("Scegli cosa tenere"),
  });
  if (!go) return;
  state.open.add(x.path);
  await gitWork(x, () => invoke(cmd, { path: x.path, ...args, keep: true }));
  solve(x);
}

/** Scarica gli aggiornamenti di tutti i progetti, pochi per volta, e alla fine dice com'è andata. */
async function pullAll() {
  const todo = (state.projects || []).filter((x) => x.work?.branch && x.work.remote && !x.work.merging && x.reason !== "unreadable");
  const news = [], problems = [];
  await run("pull-all", async () => {
    const queue = [...todo];
    const worker = async () => {
      for (let x = queue.shift(); x; x = queue.shift()) {
        if (state.busy.has(x.path)) continue;
        state.busy.add(x.path);
        render();
        try {
          const out = await invoke("pull", { path: x.path, keep: false });
          if (out.conflict) problems.push([x.name, t("le stesse righe sono cambiate anche qui: aprilo e premi «Pull» per scegliere cosa tenere.")]);
          else if (out.commits) news.push(`${x.name}: ${count(out.commits, t("commit scaricato"), t("commit scaricati"))}`);
        } catch (err) { problems.push([x.name, String(err)]); }
        state.busy.delete(x.path);
        await reread(x.path).catch(() => {});
        render();
      }
    };
    await Promise.all([1, 2, 3, 4].map(worker));
  });
  if (!problems.length) {
    toast(news.length ? (news.length === 1 ? news[0] : t("{n} progetti aggiornati", { n: news.length })) : t("Era già tutto aggiornato"));
    return;
  }
  ask({
    title: t("Pull di tutti i progetti"),
    body: [
      news.length > 0 && el("div", {}, news.map((n) => p(n, "text"))),
      el("ul", { class: "outcome" }, problems.map(([name, text]) => el("li", {}, el("strong", { textContent: name }), p(text, "soft text")))),
    ].filter(Boolean),
    action: "OK", notice: true,
  });
}

// ------------------------------------------------------------ vedere e tornare indietro

/** Le modifiche riga per riga: aggiunte, tolte e un po' di contorno. */
function diffView(diff) {
  if (!diff.files.length) return p(t("Non ci sono righe da mostrare: è cambiato solo il nome o un permesso."), "soft");
  const names = { "+": t("aggiunta"), "-": t("tolta") };
  return el("div", { class: "diff", tabIndex: 0 },
    diff.files.map((f) => el("section", {},
      el("h3", { class: "text", textContent: f.path }),
      f.binary ? p(t("Immagine, documento o file molto grande: non si può mostrare riga per riga."), "soft")
        : !f.lines.length ? p(t("File vuoto, o cambiato solo nei permessi."), "soft")
          : el("div", { class: "lines" }, f.lines.map((l) => el("div", { class: { "+": "plus", "-": "minus", "@": "jump" }[l.kind] || "", "aria-label": names[l.kind] ? `${names[l.kind]}: ${l.text}` : false }, l.kind === "@" ? "⋯" : el("span", { textContent: l.text || " " })))),
      f.cut && p(t("Il resto è troppo lungo per mostrarlo qui."), "soft"))),
    diff.more > 0 && p(t("e altri {n} file", { n: diff.more }), "soft"));
}

const canDiscard = (c) => !["nested", "submodule", "conflict"].includes(c.kind);

async function showChange(x, c) {
  let diff = null;
  await run(`look:${x.path}`, async () => { diff = await invoke("look", { path: x.path, what: c.path, commit: false }); });
  if (!diff) return;
  await ask({
    title: t("Cosa è cambiato"), wide: true,
    body: [diffView(diff), canDiscard(c) && btn(t("Scarta queste modifiche…"), () => { dialog.close(); discard(x, [c]); })].filter(Boolean),
    action: t("Chiudi"), notice: true,
  });
}

async function discard(x, list) {
  const done = await ask({
    title: list.length === 1 ? t("Scarta le modifiche a un file") : t("Scarta le modifiche a {n} file", { n: list.length }),
    body: [
      p(list.slice(0, 8).map((c) => c.path).concat(list.length > 8 ? [t("e altri {n} file", { n: list.length - 8 })] : []).join("\n"), "text"),
      p(t("I file tornano com'erano nell'ultimo commit, e quelli nuovi spariscono dal progetto. La versione di adesso va nel Cestino, da dove puoi riprenderla."), "text"),
    ],
    action: t("Scarta"), danger: true,
    submit: async () => { await invoke("discard", { path: x.path, files: list.map((c) => c.path) }); return true; },
  });
  await gitWork(x, async () => {});
  if (done) toast(list.length === 1 ? t("Modifiche scartate: la versione di prima è nel Cestino") : t("{n} file scartati: le versioni di prima sono nel Cestino", { n: list.length }));
}

async function showHistory(x) {
  let list = null;
  await run(`history:${x.path}`, async () => { list = await invoke("history", { path: x.path }); });
  if (!list) return;
  const act = (text, work) => btn(text, () => { dialog.close(); work(); });
  await ask({
    title: t("Commit di {project}", { project: x.name }), wide: true,
    body: [list.length ? el("ul", { class: "branches" }, list.map((c, i) => el("li", {},
      el("div", { class: "grow" }, el("strong", { class: "text", textContent: c.title || t("Senza messaggio"), title: c.title }),
        el("div", { class: "soft", textContent: [c.author, ago(c.when), !c.online && t("da caricare")].filter(Boolean).join(", ") })),
      act(t("Vedi"), () => showCommit(x, c)),
      act(t("Annulla…"), () => undo(x, c, i === 0 && !c.online)))))
      : p(t("Non c'è ancora nessun commit."), "soft")],
    action: t("Chiudi"), notice: true,
  });
}

async function showCommit(x, c) {
  let diff = null;
  await run(`look:${x.path}`, async () => { diff = await invoke("look", { path: x.path, what: c.id, commit: true }); });
  if (!diff) return;
  await ask({
    title: c.title || t("Senza messaggio"), wide: true,
    body: [p([c.author, ago(c.when), c.id.slice(0, 7)].filter(Boolean).join(", "), "soft text"), diffView(diff),
      btn(t("Torna ai commit"), () => { dialog.close(); showHistory(x); })],
    action: t("Chiudi"), notice: true,
  });
}

/** L'ultimo commit non caricato si toglie; gli altri si annullano con un commit contrario. */
async function undo(x, c, last) {
  const done = await ask({
    title: t("Annulla «{title}»", { title: c.title }),
    body: last ? [c.merge ? p(t("Il progetto torna a prima di questa unione. I commit uniti restano nel loro ramo, le scelte fatte sui conflitti si perdono."), "text")
      : p(t("Il commit sparisce e le sue modifiche tornano tra quelle da salvare: i file non cambiano."), "text")]
      : [p(t("Aggiungo un commit nuovo che fa il contrario di questo. La cronologia resta intatta, quindi va bene anche se il commit è già su GitHub."), "text"),
        p(t("Su GitHub cambia solo quando premi «Push»."), "soft")],
    action: t("Annulla il commit"),
    submit: async () => {
      if (!last) { await invoke("revert_commit", { path: x.path, id: c.id }); return true; }
      const message = await invoke("undo_commit", { path: x.path, id: c.id });
      const draft = draftOf(x);
      if (!draft.box.value.trim()) draft.box.value = message;
      return true;
    },
  });
  await gitWork(x, async () => {});
  if (done) toast(t("Annullato «{title}»", { title: c.title }));
}

// ------------------------------------------------------------ conflitti

/** Un file alla volta, finché non resta niente da scegliere; poi si completa. */
async function solve(x, only) {
  for (;;) {
    let list = null;
    await run(x.path, async () => { list = await invoke("conflicts", { path: x.path }); });
    if (!list) break;
    const c = list.find((f) => f.path === only) || list[0];
    only = null;
    if (!c) { await endMerge(x, false); return; }
    if (!(await solveFile(x, c, list.length))) break;
  }
  await gitWork(x, async () => {});
}

function solveFile(x, c, left) {
  const here = t("La mia"), there = t("Quella in arrivo");
  let answer = null;
  const picks = [];
  const group = (name, options, onpick) => el("div", { class: "row picks", role: "radiogroup", "aria-label": name },
    options.map(([value, text]) => el("label", { class: "check" }, el("input", { type: "radio", name, onchange: () => onpick(value) }), el("span", { textContent: text }))));
  const whole = [["mine", c.mine_gone ? t("Tienilo eliminato, come da me") : t("Tieni la mia")], ["theirs", c.theirs_gone ? t("Tienilo eliminato, come in arrivo") : t("Tieni quella in arrivo")]];
  const body = [p(left === 1 ? t("È l'ultimo file da decidere.") : t("File da decidere: {n}", { n: left }), "soft")];
  if (!c.parts) {
    body.push(p(c.mine_gone || c.theirs_gone ? t("Da una parte il file è stato eliminato, dall'altra modificato.") : t("Questo file si può tenere solo intero, in una delle due versioni."), "text"),
      group("whole", whole, (v) => { answer = v; }));
  } else {
    const points = el("div", { class: "diff", tabIndex: 0 });
    const radios = [];
    for (const [i, part] of c.parts.entries()) {
      if (part.same !== undefined) {
        const all = part.same.replace(/\n$/, "").split("\n");
        // Del testo uguale basta quello vicino ai punti da scegliere.
        const start = i === 0 ? [] : all.slice(0, 3), rest = all.slice(start.length);
        const end = i === c.parts.length - 1 ? [] : rest.slice(-3);
        const cut = rest.length > end.length;
        points.append(el("div", { class: "lines" }, start.map((l) => el("div", {}, el("span", { textContent: l || " " }))), cut && el("div", { class: "jump", textContent: "⋯" }), end.map((l) => el("div", {}, el("span", { textContent: l || " " })))));
        continue;
      }
      const n = picks.push(null) - 1;
      const block = (title, text) => el("div", { class: "side" }, el("h3", { textContent: title }),
        el("div", { class: "lines" }, text ? text.replace(/\n$/, "").split("\n").map((l) => el("div", {}, el("span", { textContent: l || " " }))) : el("div", { class: "jump", textContent: t("niente") })));
      const mine = block(here, part.choice.mine), theirs = block(there, part.choice.theirs);
      const choose = (v) => { picks[n] = v; mine.classList.toggle("out", v === "theirs"); theirs.classList.toggle("out", v === "mine"); };
      const row = group(`p${n}`, [["mine", here], ["theirs", there], ["both", t("Tutte e due")]], choose);
      radios.push((v) => { row.querySelectorAll("input")[v === "mine" ? 0 : 1].checked = true; choose(v); });
      points.append(el("section", { class: "point" }, mine, theirs, row));
    }
    const every = (v) => radios.forEach((set) => set(v));
    body.push(points, el("div", { class: "row" },
      picks.length > 1 && btn(t("Tieni sempre la mia"), () => every("mine")),
      picks.length > 1 && btn(t("Tieni sempre quella in arrivo"), () => every("theirs")),
      c.edited && el("label", { class: "check" }, el("input", { type: "checkbox", onchange: (e) => { answer = e.target.checked ? "disk" : null; } }), el("span", { textContent: t("L'ho già sistemato in un editor: usa il file com'è adesso") }))));
  }
  return ask({
    title: c.path, wide: true, body, action: left === 1 ? t("Salva e completa") : t("Salva e continua"),
    submit: async () => {
      if (!answer && (!picks.length || picks.includes(null))) throw t("Scegli cosa tenere in ogni punto.");
      await invoke("resolve", { path: x.path, file: c.path, answer: answer || { parts: picks } });
      return true;
    },
  });
}

async function endMerge(x, cancel) {
  if (cancel && !(await ask({
    title: t("Annulla l'unione"),
    body: [p(t("Il progetto torna com'era prima di unire. Le scelte fatte finora si perdono."), "text")],
    action: t("Torna a prima"), danger: true,
  }))) return;
  await gitWork(x, async () => {
    await invoke("end_merge", { path: x.path, cancel });
    toast(cancel ? t("Unione annullata, è tutto come prima") : t("Unione completata"));
  });
}

/** I rami del progetto: crearne uno, passare a un altro, unirli, eliminarli. */
async function showBranches(x) {
  let found = null;
  await run(x.path, async () => { found = await invoke("branches", { path: x.path }); });
  if (!found) return;
  const { current, main, branches } = found;
  const act = (text, work, look = "") => btn(text, () => { dialog.close(); work(); }, look);
  const row = (b) => {
    const now = b.name === current;
    const about = [
      !b.local && t("solo su GitHub"),
      !now && current && (b.ahead ? (b.ahead === 1 ? t("1 commit da unire") : t("{n} commit da unire", { n: b.ahead })) : t("già unito")),
      ago(b.when),
    ].filter(Boolean).join(", ");
    return el("li", {},
      el("div", { class: "grow" }, el("strong", { class: "text", textContent: b.name, title: b.name }), el("div", { class: "soft", textContent: about })),
      now ? el("span", { class: "pill", textContent: t("attuale") }) : [
        current && b.ahead > 0 && act(t("Unisci qui"), () => mergeBranch(x, b.name, current, false)),
        act(t("Passa"), () => switchBranch(x, b.name)),
        b.local && b.name !== main && act(t("Elimina…"), () => deleteBranch(x, b)),
      ].filter(Boolean));
  };
  const mine = branches.find((b) => b.name === current);
  await ask({
    title: t("Rami di {project}", { project: x.name }),
    body: [
      !current && p(t("Il progetto non è su un ramo: di solito succede quando si scarica una versione precisa. Crea un ramo da qui per tenere le tue modifiche."), "warn"),
      found.offline && p(t("Non riesco a raggiungere GitHub: i rami online sono quelli dell'ultima volta."), "warn"),
      branches.length > 0 && el("ul", { class: "branches" }, branches.map(row)),
      found.more > 0 && p(t("e altri {n} rami più vecchi, solo su GitHub", { n: found.more }), "soft"),
      el("div", { class: "row" },
        act(t("Nuovo ramo…"), () => newBranch(x, current), current ? "" : "primary"),
        mine && main && main !== current && act(t("Unisci {from} in {into}", { from: current, into: main }), () => mergeBranch(x, current, main, true))),
    ].filter(Boolean),
    action: t("Chiudi"), notice: true,
  });
}

async function newBranch(x, current) {
  const name = el("input", { type: "text", spellcheck: false, autocomplete: "off", placeholder: t("per esempio nuova-pagina") });
  const made = await ask({
    title: t("Nuovo ramo in {project}", { project: x.name }),
    body: [p(current ? t("Parte da {branch}, com'è adesso. Le modifiche non ancora salvate restano.", { branch: current }) : t("Parte da dove sei adesso. Le modifiche non ancora salvate restano."), "text"), field(t("Nome"), name)],
    action: t("Crea ramo"),
    submit: async () => {
      const wanted = name.value.trim().replace(/\s+/g, "-");
      if (!wanted) throw t("Scrivi il nome del ramo.");
      await invoke("create_branch", { path: x.path, name: wanted });
      return wanted;
    },
  });
  if (made) projectAction(x, async () => {}, t("{project} è sul ramo {branch}", { project: x.name, branch: made }));
}

const switchBranch = (x, name) => projectAction(x, () => invoke("switch_branch", { path: x.path, name }), t("{project} è sul ramo {branch}", { project: x.name, branch: name }));

/** Unisce `from` in `into`; con `away` ci si sposta prima su `into`. */
async function mergeBranch(x, from, into, away) {
  const go = await ask({
    title: t("Unisci {from} in {into}", { from, into }),
    body: [
      p(t("I commit di {from} entrano in {into}. Su GitHub non cambia niente finché non premi «Push».", { from, into }), "text"),
      away && p(t("Alla fine il progetto resta sul ramo {into}.", { into }), "soft"),
      p(t("Se i due rami cambiano le stesse righe, scegli tu cosa tenere."), "soft"),
    ].filter(Boolean),
    action: t("Unisci"),
  });
  if (!go) return;
  await join(x, "merge_branch", { name: away ? into : from, into: away }, (n) => (n ? t("{from} unito in {into}", { from, into }) : t("{into} aveva già tutto", { into })));
}

async function deleteBranch(x, b) {
  const online = el("input", { type: "checkbox" });
  const done = await ask({
    title: t("Elimina il ramo {branch}", { branch: b.name }),
    body: [
      b.unique > 0
        ? p(`${count(b.unique, t("commit è solo in questo ramo."), t("commit sono solo in questo ramo."))} ${b.online ? t("Quelli già caricati restano su GitHub, se non elimini anche lì. Gli altri si perdono.") : t("Eliminandolo si perdono.")}`, "warn")
        : p(t("I suoi commit sono già anche in un altro ramo: non si perde niente."), "text"),
      b.online && !isOthers(x) && el("label", { class: "check" }, online, el("span", { textContent: t("Elimina anche da GitHub") })),
    ].filter(Boolean),
    action: t("Elimina"), danger: true,
    submit: async () => {
      await invoke("delete_branch", { path: x.path, name: b.name, online: online.checked, force: b.unique > 0 });
      return true;
    },
  });
  if (done) projectAction(x, async () => {}, t("Ramo {branch} eliminato", { branch: b.name }));
}

function workBox(x) {
  const w = x.work;
  if (!w) return null;
  if (state.busy.has(x.path)) return p(t("Attendi… Se c'è qualcosa da decidere si apre una finestra."), "soft");
  if (!state.overview.active) return p(t("Attiva ghswitch per fare commit e caricare con l'account giusto."), "soft");
  if (w.merging) {
    const left = w.changes.filter((c) => c.kind === "conflict");
    return el("div", { class: "work" },
      p(left.length ? t("C'è un'unione da finire: due parti hanno cambiato le stesse righe di questi file.") : t("Le scelte sono fatte: manca solo di completare l'unione."), "warn"),
      left.length > 0 && el("ul", { class: "files", key: `files:${x.path}` }, left.map((c) => el("li", { class: "file" }, el("span", { class: "grow", textContent: c.path, title: c.path }), btn(t("Scegli…"), () => solve(x, c.path))))),
      el("div", { class: "row" }, btn(left.length ? t("Scegli cosa tenere") : t("Completa l'unione"), () => (left.length ? solve(x) : endMerge(x, false)), "primary"), btn(t("Annulla l'unione…"), () => endMerge(x, true))));
  }
  if (!w.branch) return el("div", { class: "work" },
    p(t("Il progetto non è su un ramo: di solito succede quando si scarica una versione precisa. Crea un ramo da qui per tenere le tue modifiche."), "warn"),
    el("div", { class: "row" }, btn(t("Nuovo ramo…"), () => newBranch(x, null), "primary"), btn(t("Rami…"), () => showBranches(x))));
  const others = isOthers(x);
  const parts = [others && p(t("Questo progetto è collegato a {repo}, che non è di un tuo account: puoi scaricarne gli aggiornamenti, ma non caricarci niente. Se ci lavori tu, crea un repo tuo.", { repo: x.repo }), "soft text"),
    !w.remote && p(t("Questo progetto è solo sul computer. «Metti su GitHub» crea il repo e lo carica."), "soft"),
    el("div", { class: "branch" }, icon("branch"), el("span", { textContent: t("Ramo {branch}", { branch: w.branch }) }), btn(t("Rami…"), () => showBranches(x)), btn(t("Commit fatti…"), () => showHistory(x)))];
  if (w.changes.length) {
    const draft = draftOf(x), kinds = KINDS();
    const picked = w.changes.filter((c) => isPicked(draft, c)).length;
    const all = el("input", { type: "checkbox", checked: picked === w.changes.length, onchange: () => {
      draft.off = new Set(all.checked ? [] : w.changes.map((c) => c.path));
      draft.on.clear();
      render();
    } });
    all.indeterminate = picked > 0 && picked < w.changes.length;
    const SHOWN = 300;
    const more = w.changes.length - SHOWN;
    const taken = w.changes.slice(SHOWN).filter((c) => isPicked(draft, c)).length;
    parts.push(
      el("label", { class: "check" }, all, el("span", { textContent: w.changes.length === 1 ? t("{picked} di 1 file modificato", { picked }) : t("{picked} di {total} file modificati", { picked, total: w.changes.length }) })),
      el("ul", { class: "files", key: `files:${x.path}` }, w.changes.slice(0, SHOWN).map((c) => el("li", { class: "file" }, el("label", { class: "check" },
        el("input", { type: "checkbox", "aria-label": c.path, checked: isPicked(draft, c), disabled: c.kind === "nested", onchange: (e) => {
          if (e.target.checked) { draft.off.delete(c.path); draft.on.add(c.path); }
          else { draft.off.add(c.path); draft.on.delete(c.path); }
          render();
        } }),
        el("span", { textContent: c.path }),
        el("span", { class: c.kind === "conflict" ? "bad" : "soft", textContent: kinds[c.kind] })),
        !["nested", "submodule"].includes(c.kind) && el("button", { type: "button", class: "link", textContent: t("Vedi"), "aria-label": t("Vedi cosa è cambiato in {file}", { file: c.path }), onclick: () => showChange(x, c) }))),
        more > 0 && el("li", { class: "soft", textContent: t("e altri {more}, di cui {taken} nel commit", { more, taken }) })),
      draft.box);
  }
  const buttons = [];
  if (w.changes.length) {
    if (w.remote && !others) buttons.push(btn(t("Commit e push"), () => commit(x, true), "primary"));
    buttons.push(btn(w.remote && !others ? t("Solo commit") : t("Commit"), () => commit(x, false), w.remote ? "" : "primary"));
  }
  if (w.changes.length) {
    const chosen = w.changes.filter((c) => isPicked(draftOf(x), c) && canDiscard(c));
    if (chosen.length) buttons.push(btn(t("Scarta…"), () => discard(x, chosen)));
  }
  if (others) buttons.push(btn(t("Crea un repo tuo…"), () => makeMine(x), "primary"));
  if (w.remote && w.ahead && !others) buttons.push(btn(t("Push ({n})", { n: w.ahead }), () => push(x), w.changes.length ? "" : "primary"));
  if (w.remote && !w.ahead && !w.published && !w.changes.length) parts.push(p(t("Non c'è ancora niente da caricare."), "soft"));
  if (w.remote) buttons.push(btn(w.behind ? t("Pull ({n})", { n: w.behind }) : t("Pull"), () => pull(x)));
  if (!w.remote) buttons.push(btn(t("Metti su GitHub…"), () => publish(x), w.changes.length ? "" : "primary"));
  if (!w.changes.length && !w.ahead && w.published) parts.push(p(t("Tutto salvato e caricato."), "ok"));
  return el("div", { class: "work" }, ...parts, el("div", { class: "row" }, buttons));
}

async function addProject() {
  const path = await invoke("choose_folder", { title: t("Quale cartella vuoi mettere su GitHub?") }).catch(showError);
  if (typeof path !== "string") return;
  await run("add-project", async () => {
    await invoke("init_project", { path });
    projectsTouched();
    const fresh = await invoke("project", { path });
    state.projects = [fresh, ...(state.projects || []).filter((x) => x.path !== path)];
    state.query = "";
    state.onlyTrouble = false;
    state.open.add(path);
    if (!fresh.repo && !fresh.work?.remote) publish(fresh);
  });
}

const REASONS = () => ({
  explicit: t("Scelto da te per questo progetto"),
  owner: t("Scelto dal proprietario su GitHub"),
  default: t("Account predefinito: il progetto non è su GitHub"),
  no_default: t("Il progetto non è su GitHub e non c'è un account predefinito"),
  unknown_owner: t("Nessun account gestisce questo proprietario"),
  unreadable: t("Git non riesce a leggere il progetto"),
});

/** A che punto è un progetto: il ramo si completa passo dopo passo, ed è spezzato se c'è qualcosa da sistemare. */
function stageOf(x) {
  const w = x.work;
  if (inTrouble(x)) return { branch: "broken", text: t("C'è qualcosa da sistemare") };
  if (!w) return { branch: "local", text: x.repo ? t("Stato non disponibile") : t("Non è ancora su GitHub") };
  if (!w.remote) return { branch: "local", text: t("Non è ancora su GitHub") };
  if (w.merging) return { branch: "broken", text: t("C'è un'unione da finire") };
  if (isOthers(x) && w.ahead) return { branch: "ahead", text: t("Hai commit tuoi: per caricarli serve un repo tuo") };
  if (w.changes.some((c) => c.kind !== "nested")) return { branch: "changed", text: t("Ci sono modifiche da mettere in un commit") };
  if (w.ahead) return { branch: "ahead", text: t("Ci sono commit da caricare") };
  if (!w.published) return { branch: "local", text: t("Non c'è ancora niente su GitHub") };
  return { branch: "synced", text: t("Tutto salvato e caricato") };
}

/** Sulla riga, il passo successivo: commit, push o collegamento a GitHub. */
function quickAction(x) {
  const w = x.work;
  if (w.merging) return btn(t("Finisci l'unione…"), () => { state.open.add(x.path); render(); }, "tint");
  if (!w.remote) return btn(t("Metti su GitHub…"), () => publish(x));
  if (w.changes.some((c) => c.kind !== "nested")) return btn(t("Commit…"), () => { state.open.add(x.path); render(); draftOf(x).box.focus(); });
  if (w.ahead) return isOthers(x) ? btn(t("Crea un repo tuo…"), () => makeMine(x)) : btn(t("Push"), () => push(x), "tint");
  return btn(t("Pull"), () => pull(x), "quiet");
}

function stop(x) {
  const open = state.open.has(x.path);
  const busy = state.busy.has(x.path);
  const toggle = () => { if (open) state.open.delete(x.path); else state.open.add(x.path); render(); };
  const todo = x.work && [
    x.work.changes.length && count(x.work.changes.length, t("modifica"), t("modifiche")),
    x.work.remote && x.work.ahead && (isOthers(x) ? count(x.work.ahead, t("commit tuo"), t("commit tuoi")) : t("{n} da caricare", { n: x.work.ahead }))].filter(Boolean).join(", ");
  const account = accountSelect(x.reason === "explicit" ? x.account : "", t("Account di {project}", { project: x.name }), (v) => useAccount(x, v),
    [["", x.reason === "explicit" ? t("Scelta automatica") : x.account ? t("{account} (automatico)", { account: x.account }) : t("Scegli account")]]);
  account.disabled = busy;
  const where = x.repo || (x.elsewhere ? t("Non su GitHub") : t("Solo su questo computer"));
  const stage = stageOf(x);
  const bar = el("div", { class: "bar" },
    el("button", { type: "button", class: "open", id: `bar:${x.path}`, "aria-expanded": String(open), onclick: toggle },
      el("span", { class: "stagebox", role: "img", title: stage.text, "aria-label": stage.text }, branch(stage.branch, stage.branch === "broken" ? "bad" : "")),
      el("span", { class: "names" },
        el("span", { class: "name", textContent: x.name, title: x.name }),
        el("span", { class: "sub", textContent: busy ? t("Attendi…") : [where, ago(x.last_used)].filter(Boolean).join(", ") })),
      todo && el("span", { class: "todo", textContent: todo }),
      icon("chevron", "turn")),
    !busy && !open && state.overview.active && x.work?.branch && quickAction(x),
    x.reason !== "unreadable" && popup(account));
  const shown = findingsOf(x).filter((f) => open || f.severity === "problem");
  const oldEmails = shown.find((f) => f.code === "history"); // una finestra sola per tutte le email
  const fixes = shown.map((f) => el("div", { class: "fix" },
    p(f.text, f.severity === "problem" ? "bad text" : "warn text"), busy || (f.code === "history" && f !== oldEmails) ? null : remedy(x, f.code)));
  const panel = open && el("div", { class: "panel" },
    workBox(x),
    el("div", { class: "about" }, p(REASONS()[x.reason], "soft"), p(x.path, "soft text")),
    el("div", { class: "row" },
      x.repo && !isOthers(x) && btn(t("Cambia proprietario"), () => changeOwner(x)),
      x.repo && !isOthers(x) && x.account && btn(t("Cambia nome…"), () => renameRepo(x.repo, x)),
      x.repo && !isOthers(x) && x.account && btn(t("Gestisci repo…"), () => manageRepo(x.repo, x)),
      isOthers(x) && !x.account && btn(t("È di un mio account"), () => assignOwner(ownerOf(x))),
      !isOthers(x) && x.account && x.work?.branch && !oldEmails && btn(t("Correggi i commit…"), () => fixHistory(x)),
      btn(t("Regole per le AI…"), () => editRules(x)),
      btn(t("Mostra cartella"), () => invoke("reveal", { path: x.path }).catch(showError)),
      x.repo && btn(t("Apri su GitHub"), () => invoke("open_github", { page: x.repo }).catch(showError)),
      btn(t("Togli dall'elenco…"), () => hideProject(x))));
  return el("li", { key: x.path }, bar, ...fixes, panel);
}

function track(name, stops, title = t("Senza account")) {
  return el("section", { class: "section" },
    el("header", {}, name && avatar(name),
      el("h2", { textContent: name || title }),
      el("span", { class: "soft", textContent: count(stops.length, t("progetto"), t("progetti")) })),
    el("ul", { class: "group" }, stops.map(stop)));
}

function projectsPage() {
  const all = state.projects || [];
  const troubled = all.filter(inTrouble).length;
  if (!troubled) state.onlyTrouble = false;
  const search = el("input", { id: "q", type: "search", placeholder: t("Cerca un progetto"), "aria-label": t("Cerca un progetto"), value: state.query, oninput: () => { state.query = search.value; render(); } });
  const head = pageHead(t("Progetti"),
    troubled > 0 && el("label", { class: "check toggle" },
      el("input", { id: "trouble", type: "checkbox", checked: state.onlyTrouble, onchange: (e) => { state.onlyTrouble = e.target.checked; render(); } }),
      el("span", { textContent: t("Da sistemare ({n})", { n: troubled }) })),
    all.length > 1 && state.overview.active && Object.assign(btn(state.busy.has("pull-all") ? t("Attendi…") : t("Pull di tutti"), pullAll), { disabled: state.busy.has("pull-all") }),
    searchField(search), refreshButton("rescan", state.scanning, scan),
    el("button", { type: "button", class: "btn square", id: "add", title: t("Aggiungi progetto"), "aria-label": t("Aggiungi progetto"), onclick: addProject }, icon("plus")));
  if (state.projectsError) return [head, p(state.projectsError, "bad text")];
  if (!state.projects) return [head, empty(place("folder"), t("Cerco i progetti"), t("La prima volta il Mac può chiederti il permesso di leggere Scrivania e Documenti."))];
  if (!all.length) {
    return [head, empty(place("folder"), t("Nessun progetto trovato"),
      t("Se il Mac ti ha chiesto il permesso di leggere le cartelle e hai detto no, riattivalo in Impostazioni di Sistema, Privacy e sicurezza, File e cartelle."),
      btn(t("Scegli dove cercare"), () => go("settings")), btn(t("Scarica da GitHub"), () => go("github"), "primary"))];
  }
  const q = state.query.trim().toLowerCase();
  const list = all.filter((x) => (!state.onlyTrouble || inTrouble(x)) &&
    (!q || `${x.name} ${x.repo || ""} ${x.path}`.toLowerCase().includes(q)));
  if (!list.length) return [head, empty(place("folder"), t("Nessun progetto con questo nome"))];
  const names = state.overview.accounts.map((a) => a.name);
  const own = list.filter((x) => !isOthers(x));
  const groups = [[null, own.filter((x) => !names.includes(x.account))], ...names.map((n) => [n, own.filter((x) => x.account === n)]),
    [null, list.filter(isOthers), t("Collegati a repo di altri")]];
  return [head, ...groups.filter(([, s]) => s.length).map((g) => track(...g))];
}

// ------------------------------------------------------------ GitHub

async function download(repo) {
  const parent = await invoke("choose_folder", { title: t("Dove metto {name}?", { name: repo.full_name.split("/")[1] }) }).catch(showError);
  if (typeof parent !== "string") return;
  await run(`clone:${repo.full_name}`, async () => {
    const path = await invoke("clone_repo", { fullName: repo.full_name, parent });
    if (!path) { toast(t("Annullato, non ho scaricato niente")); return; }
    projectsTouched();
    const fresh = await invoke("project", { path });
    state.projects = [fresh, ...(state.projects || [])];
    toast(t("{repo} scaricato in {path}", { repo: repo.full_name, path }));
  });
}

/** Un repo nuovo da zero, e se si vuole la sua cartella sul computer. */
async function newRepo() {
  const fields = repoFields(state.repoAccount || state.overview.accounts.find((a) => a.is_default)?.name, "");
  if (!fields) return;
  const local = el("input", { type: "checkbox", checked: true });
  const done = await ask({
    title: t("Nuovo repo su GitHub"),
    body: [...fields.rows,
      el("label", { class: "check" }, local, el("span", { textContent: t("Crea anche la cartella su questo computer") })),
      p(t("Hai già i file in una cartella? Usa «+» nella pagina Progetti."), "soft")],
    action: t("Crea repo"),
    submit: () => invoke("new_repo", fields.get()),
  });
  if (!done) return;
  toast(t("{repo} creato su GitHub", { repo: done }));
  loadRepos();
  if (local.checked) await download({ full_name: done });
}

const projectAt = (path) => (state.projects || []).find((x) => x.path === path);

/** Dov'è un repo su questo computer, e cosa c'è solo lì. */
function localText(c) {
  const only = [
    c.changed_files === 1 ? t("1 file modificato solo qui") : c.changed_files > 1 && t("{n} file modificati solo qui", { n: c.changed_files }),
    c.commits_to_push === 1 ? t("1 commit solo qui") : c.commits_to_push > 1 && t("{n} commit solo qui", { n: c.commits_to_push }),
  ].filter(Boolean);
  const where = { name: c.name.trim(), repo: c.linked_to };
  const text = c.how === "linked" ? t("Sul computer: {name}", where)
    : c.how === "same_name" ? (c.linked_to ? t("Sul computer c'è {name}, ma è collegata a {repo}", where) : t("Sul computer c'è una cartella con lo stesso nome: {name}", where))
    : c.has_everything ? (c.linked_to ? t("Hai già tutto in {name}, collegata a {repo}", where) : t("Hai già tutto in {name}, non ancora collegata", where))
    : c.linked_to ? t("Stesso progetto di {name}, collegata a {repo}", where) : t("Stesso progetto di {name}, non ancora collegata", where);
  return [text, ...only].join(", ");
}

/** Collega a un repo la cartella che è già lo stesso progetto. */
async function linkFolder(r) {
  const name = r.local.name.trim();
  await run(`clone:${r.full_name}`, async () => {
    const done = await invoke("change_owner", { path: r.local.path, target: r.full_name });
    if (!done) { toast(t("Annullato, non è cambiato niente")); return; }
    await reread(r.local.path);
    toast(t("{name} è collegata a {repo}", { name, repo: r.full_name }));
  });
  loadRepos();
}

function githubPage() {
  const search = el("input", { id: "rq", type: "search", placeholder: t("Cerca su GitHub"), "aria-label": t("Cerca tra i repo"), value: state.repoQuery, oninput: () => { state.repoQuery = search.value; render(); } });
  const filter = accountSelect(state.repoAccount, t("Mostra i repo di"), (v) => { state.repoAccount = v; render(); }, [["", t("Tutti gli account")]]);
  const head = pageHead("GitHub", popup(filter), searchField(search), refreshButton("reload", state.reposLoading, loadRepos), btn(t("Nuovo repo"), newRepo, "primary"));
  if (!state.repos) return [head, empty(place("cloud"), t("Leggo i repo da GitHub"))];
  const errors = state.repos.errors.map(([name, text]) => el("div", { class: "notice problem" }, icon("warning"),
    p(name ? t("Non riesco a leggere i repo di {name}: {text}", { name, text }) : text, "text"), name && btn(t("Vai all'account"), () => go("accounts"))));
  const q = state.repoQuery.trim().toLowerCase();
  const hidden = new Set((settings?.hidden_repos || []).map((r) => r.toLowerCase()));
  const list = state.repos.repos.filter((r) => !hidden.has(r.full_name.toLowerCase()) && (!q || r.full_name.toLowerCase().includes(q)) && (!state.repoAccount || r.accounts.includes(state.repoAccount)));
  const rows = list.map((r) => {
    const here = r.local;
    const linked = here?.how === "linked";
    const busy = state.busy.has(`clone:${r.full_name}`);
    return el("li", {},
      el("span", { class: "avatars", role: "img", "aria-label": t("Account: {names}", { names: r.accounts.join(", ") }), title: r.accounts.join(", ") }, r.accounts.slice(0, 2).map((a) => avatar(a))),
      el("span", { class: "names" },
        el("button", { type: "button", class: "link name", title: t("Apri {repo} su GitHub", { repo: r.full_name }), textContent: r.full_name, onclick: () => invoke("open_github", { page: r.full_name }).catch(showError) }),
        el("span", { class: "sub" }, r.private && icon("lock"), [r.private ? t("Privato") : t("Pubblico"), r.archived && t("archiviato"), ago(Date.parse(r.updated_at) / 1000)].filter(Boolean).join(", ")),
        here && el("span", { class: "sub", title: here.path, textContent: localText(here) })),
      canRename(r) && btn(t("Gestisci…"), () => manageRepo(r.full_name, linked ? projectAt(here.path) : null)),
      here && btn(t("Mostra cartella"), () => invoke("reveal", { path: here.path }).catch(showError)),
      here?.how === "same_history" && !here.linked_to && btn(t("Collega"), () => linkFolder(r), "tint"),
      here?.how === "same_history" && !here.has_everything && here.linked_to && btn(t("Scarica una copia"), () => download(r)),
      !linked && here?.how !== "same_history" && Object.assign(btn(busy ? t("Scarico…") : t("Scarica"), () => download(r), "tint"), { disabled: busy }));
  });
  if (!rows.length) return [head, ...errors, !errors.length && empty(place("cloud"), q || state.repoAccount ? t("Nessun repo trovato") : t("I tuoi account non hanno ancora repo"))].filter(Boolean);
  return [head, ...errors, el("ul", { class: "group table" }, rows)];
}

// ------------------------------------------------------------ account

function tokenLine(name) {
  const token = state.tokens[name];
  const shown = (cls, symbol, text, ...more) => el("span", { class: "state" }, symbol && icon(symbol, cls), el("span", { class: cls, textContent: text }), ...more);
  if (!token) return shown("", null, t("Controllo…"));
  if (token.error) return shown("bad", "warning", t("Non funziona: {error}", { error: token.error }), btn(t("Riprova"), () => { delete state.tokens[name]; render(); checkTokens(); }));
  if (token.warnings.length) return shown("warn", "warning", token.warnings.join(" "));
  return shown("ok", "check", t("Valido"));
}

async function replaceToken(a) {
  const token = el("input", { type: "password", autocomplete: "off", spellcheck: false, required: true });
  const done = await ask({
    title: t("Nuovo token per {account}", { account: a.name }),
    body: [
      p(t("Entra su GitHub come {login}, crea il token e incollalo qui.", { login: a.login })),
      btn(t("Crea il token su GitHub"), () => invoke("open_github", { page: "new-token" }).catch(showError)),
      field("Token", token),
    ],
    action: t("Sostituisci token"),
    submit: () => invoke("replace_token", { name: a.name, token: token.value }).then(() => true),
  });
  token.value = "";
  if (done) { delete state.tokens[a.name]; toast(t("Token di {account} sostituito", { account: a.name })); render(); checkTokens(); }
}

const EMAIL_HINT = () => t("È l'email privata che ti dà GitHub: collega i commit al tuo profilo senza mostrare il tuo indirizzo vero.");

function makeDefault(name) {
  return run("default", async () => {
    await invoke("set_default", { name });
    toast(t("{name} è l'account predefinito", { name }));
    accountsChanged();
  });
}

async function editAccount(a) {
  let choices = null, noreply = null;
  await run(`edit:${a.name}`, async () => {
    [choices, noreply] = await Promise.all([
      invoke("owner_choices", { name: a.name }),
      invoke("noreply_email", { name: a.name }).catch(() => null), // è solo un suggerimento
    ]);
  });
  if (!choices) return;
  const text = (value, extra = {}) => el("input", { type: "text", value, autocomplete: "off", spellcheck: false, required: true, ...extra });
  const name = text(a.name), commitName = text(a.commit_name), email = text(a.commit_email, { type: "email" });
  const own = new Set(a.owners.map((o) => o.toLowerCase()));
  const boxes = choices.map((o) => {
    const box = el("input", { type: "checkbox", checked: own.has(o.name.toLowerCase()), disabled: Boolean(o.taken_by) });
    return { box, name: o.name, row: el("label", { class: "check" }, box, el("span", { textContent: o.taken_by ? t("{owner} (già di {account})", { owner: o.name, account: o.taken_by }) : o.name })) };
  });
  const others = text("", { required: false });
  const suggestion = noreply && noreply !== a.commit_email
    ? [btn(t("Usa l'email privata di GitHub"), () => { email.value = noreply; }), p(`${noreply}. ${EMAIL_HINT()}`, "soft text")] : [];
  const done = await ask({
    title: t("Modifica {account}", { account: a.name }),
    body: [
      field(t("Nome breve"), name), field(t("Nome che compare nei commit"), commitName), field(t("Email che compare nei commit"), email), ...suggestion,
      el("fieldset", {}, el("legend", { textContent: t("Usalo per i progetti di") }), boxes.map((b) => b.row)),
      field(t("Altri utenti o organizzazioni GitHub, separati da virgola"), others),
      p(t("Vale per i prossimi commit. Quelli già fatti si correggono aprendo il progetto in Progetti."), "soft"),
    ],
    action: t("Salva modifiche"),
    submit: async () => {
      const typed = others.value.split(",").map((s) => s.trim()).filter(Boolean);
      const owners = [...boxes.filter((b) => b.box.checked).map((b) => b.name), ...typed];
      const edit = { name: name.value.trim(), commit_name: commitName.value, commit_email: email.value, owners };
      try {
        const out = await invoke("update_account", { name: a.name, edit });
        if (edit.name !== a.name) delete state.tokens[a.name];
        return out;
      } finally { await accountsChanged(); }
    },
  });
  if (!done) return;
  toast(done.updated ? `${t("Modifiche salvate")}. ${count(done.updated, t("progetto aggiornato"), t("progetti aggiornati"))}` : t("Modifiche salvate"));
  if (done.problems.length) showError(`${t("Account modificato, ma resta qualcosa da sistemare.")}\n${done.problems.join("\n")}`);
  checkTokens();
}

async function removeAccount(a) {
  const done = await ask({
    title: t("Rimuovere l'account {account}?", { account: a.name }),
    body: [p(t("Il token viene cancellato da questo computer. I progetti e i repo su GitHub restano dove sono, ma non avranno più un account."))],
    action: t("Rimuovi account"), danger: true,
    submit: () => invoke("remove_account", { name: a.name }).then(() => true).finally(accountsChanged),
  });
  if (done) { delete state.tokens[a.name]; toast(t("Account {account} rimosso", { account: a.name })); render(); }
}

function accountCard(a) {
  const fact = (label, value) => el("div", { class: "fact" }, el("span", { textContent: label }), typeof value === "string" ? el("span", { textContent: value }) : value);
  return el("section", { key: a.name, class: "section account" }, el("div", { class: "group" },
    el("div", { class: "who" }, avatar(a.name, "big"),
      el("div", { class: "names" }, el("h2", { class: "badge", textContent: a.name }), el("span", { class: "soft", textContent: a.login })),
      a.is_default && el("span", { class: "pill", textContent: t("Predefinito"),
        title: t("L'account che firma i commit dei progetti non ancora su GitHub. Per gli altri lo sceglie il proprietario del repo.") })),
    fact(t("Nome nei commit"), a.commit_name),
    fact(t("Email nei commit"), a.commit_email),
    fact(t("Gestisce i progetti di"), a.owners.join(", ") || t("nessuno")),
    fact("Token", tokenLine(a.name)),
    el("div", { class: "actions" },
      btn(state.busy.has(`edit:${a.name}`) ? t("Un momento…") : t("Modifica"), () => editAccount(a)),
      !a.is_default && btn(t("Rendi predefinito"), () => makeDefault(a.name)),
      btn(t("Sostituisci token"), () => replaceToken(a)),
      btn(t("Rimuovi"), () => removeAccount(a), "danger"))));
}

/** Il modulo si costruisce una volta sola: ridisegnare la pagina non cancella ciò che si sta scrivendo. */
let addForm = null;
function buildAddForm() {
  const token = el("input", { type: "password", autocomplete: "off", spellcheck: false, required: true });
  const message = el("div", { "aria-live": "polite" });
  const verify = el("button", { class: "btn", textContent: t("Verifica") });
  const last = el("li", { inert: true });
  const verifyForm = el("form", {
    class: "stack",
    onsubmit: async (e) => {
      e.preventDefault();
      verify.disabled = token.disabled = true; // il token verificato è quello che si salva
      last.inert = true;
      message.replaceChildren(p(t("Chiedo a GitHub…"), "soft"));
      try {
        const check = await invoke("check_token", { token: token.value });
        message.replaceChildren(p(t("Token valido: è di {login}", { login: check.login }), "ok"), ...check.warnings.map((w) => p(w, "warn text")));
        fillDetails(check);
      } catch (err) {
        message.replaceChildren(p(String(err), "bad text"));
      }
      verify.disabled = token.disabled = false;
    },
  }, field("Token", token), verify, message);

  function fillDetails(check) {
    const text = (value, extra = {}) => el("input", { type: "text", value, autocomplete: "off", spellcheck: false, required: true, ...extra });
    const name = text(check.login.toLowerCase());
    const commitName = text("");
    const email = text(check.email || "", { type: "email" });
    const boxes = check.owners.map((o) => {
      const box = el("input", { type: "checkbox", checked: !o.taken_by && o.name === check.login, disabled: Boolean(o.taken_by) });
      return { box, name: o.name, row: el("label", { class: "check" }, box, el("span", { textContent: o.taken_by ? t("{owner} (già di {account})", { owner: o.name, account: o.taken_by }) : o.name })) };
    });
    const error = p("", "bad text");
    const save = el("button", { class: "btn primary", textContent: t("Aggiungi account") });
    last.replaceChildren(el("h2", { textContent: t("Completa l'account") }), el("form", {
      class: "stack",
      onsubmit: async (e) => {
        e.preventDefault();
        save.disabled = true;
        error.textContent = "";
        try {
          await invoke("add_account", {
            name: name.value.trim(), commitName: commitName.value, commitEmail: email.value,
            owners: boxes.filter((b) => b.box.checked).map((b) => b.name), token: token.value,
          });
          closeAdd();
          toast(t("Account {account} aggiunto", { account: name.value.trim() }));
          await accountsChanged();
          checkTokens();
        } catch (err) {
          const before = state.overview.accounts.length;
          await loadOverview();
          if (state.overview.accounts.length > before) { // salvato, ma qualcosa dopo non è riuscito
            closeAdd();
            await accountsChanged();
            showError(t("L'account è stato aggiunto, ma non ho potuto aggiornare git: {error}", { error: err }));
            return;
          }
          error.textContent = String(err);
          save.disabled = false;
        }
      },
    },
    field(t("Nome breve, per riconoscerlo qui (es. personale, studio)"), name),
    field(t("Nome che compare nei commit"), commitName),
    field(t("Email che compare nei commit"), email),
    check.email && p(`${EMAIL_HINT()} ${t("Se preferisci puoi scriverne un'altra.")}`, "soft"),
    el("fieldset", {}, el("legend", { textContent: t("Usalo per i progetti di") }), boxes.map((b) => b.row)),
    error, save));
    last.inert = false;
    commitName.focus();
  }
  token.addEventListener("input", () => { last.inert = true; });

  last.append(el("h2", { textContent: t("Completa l'account") }), p(t("Nome, email dei commit e progetti da gestire.")));
  const steps = el("ol", { class: "steps" },
    el("li", {}, el("h2", { textContent: t("Crea il token su GitHub") }),
      p(t("Il token è la chiave con cui ghswitch entra per te. Nel browser entra con l'utente che vuoi aggiungere, scegli la scadenza, premi «Generate token» e copialo.")),
      btn(t("Apri GitHub"), () => invoke("open_github", { page: "new-token" }).catch(showError))),
    el("li", {}, el("h2", { textContent: t("Incollalo qui") }), p(t("Resta nel Portachiavi di questo computer."), "soft"), verifyForm),
    last);
  return { node: steps, clear: () => { token.value = ""; } };
}
function closeAdd() {
  if (addForm) addForm.clear();
  addForm = null;
  state.adding = false;
}

function accountsPage() {
  const { accounts } = state.overview;
  if (state.adding || !accounts.length) {
    addForm ??= buildAddForm();
    return [pageHead(accounts.length ? t("Aggiungi un account") : t("Aggiungi il primo account"),
      accounts.length > 0 && btn(t("Annulla"), () => { closeAdd(); render(); })), addForm.node];
  }
  return [pageHead(t("Account"), btn(t("Aggiungi account"), () => { state.adding = true; render(); }, "primary")),
    ...accounts.map(accountCard)];
}

// ------------------------------------------------------------ impostazioni

let settings = null;
async function loadSettings() {
  try { settings = await invoke("settings"); } catch (err) { showError(err); }
  render();
}

function setActive(on) {
  return run("active", async () => {
    const active = await invoke("set_active", { on });
    await loadOverview();
    toast(active === on ? (on ? t("ghswitch è attivo") : t("ghswitch è spento")) : t("Annullato, non è cambiato niente"));
    if (active === on) state.projects = null; // i problemi di prima non valgono più
    scan();
  });
}

function toggleSwitch(label, checked, disabled, onchange) {
  return el("input", { type: "checkbox", class: "switch", role: "switch", "aria-label": label, checked, disabled, onchange: (e) => onchange(e.target.checked) });
}

function languageSelect() {
  const { available } = language;
  const automatic = [["", t("Come il computer")]];
  const select = el("select", { "aria-label": t("Lingua"), onmousedown: () => { choosing = true; }, onblur: chosen, onkeydown: chosen,
    onchange: () => { choosing = false; setLanguage(select.value || null); } },
    [...automatic, ...available].map(([v, name]) => el("option", { value: v, textContent: name })));
  select.value = language.chosen || "";
  return select;
}
/** Cambia subito tutta l'app, senza riavviarla. */
const setLanguage = (code) => run("language", async () => {
  useLanguage(await invoke("set_language", { code }));
  closeAdd(); // costruito con le parole di prima
  drafts.forEach((d, path) => { if (!d.box.value) drafts.delete(path); });
  await loadOverview();
  state.tokens = {};
  if (state.repos) loadRepos();
  scan(); // anche i problemi trovati sono scritti nella lingua di prima
});

const AGENT_NAMES = () => ({ claude: t("Claude, chat e Claude Code"), codex: t("ChatGPT e Codex") });
const otherAgent = () => {
  const text = el("textarea", { readOnly: true, rows: 11, class: "code", value: settings.agent_config, "aria-label": t("Configurazione"), onfocus: () => text.select() });
  return ask({
    title: t("Collega un altro agente"), action: t("Chiudi"), notice: true, wide: true,
    body: [p(t("Vale per ogni agente che usa il protocollo MCP, come Cursor. Copia questo testo nella sua configurazione."), "text"), text,
      btn(t("Copia"), () => { text.select(); if (document.execCommand("copy")) toast(t("Copiato")); })],
  });
};

function settingsPage() {
  const head = pageHead(t("Impostazioni"));
  if (!settings) return [head];
  const { active, accounts } = state.overview;
  const change = (cmd, args) => run("settings", async () => { await invoke(cmd, args); await loadSettings(); });
  const pick = async () => {
    const path = await invoke("choose_folder", { title: t("Dove sono i tuoi progetti?") }).catch(showError);
    if (typeof path === "string") { await change("add_root", { path }); scan(); }
  };
  const setting = (title, texts, control) => el("div", { class: "setting" }, el("div", {}, el("h2", { textContent: title }), texts), control);
  return [head,
    el("section", { class: "section group" },
      setting(t("ghswitch attivo"), [
        p(accounts.length ? t("Git usa da solo l'account giusto per ogni progetto e controlla ciò che stai per pubblicare. Prima di cambiare la configurazione di git ne salvo una copia; spegnendolo torna com'era. Spegnilo prima di cancellare l'app.")
          : t("Prima aggiungi un account."), "soft"),
        settings.movable && p(t("Sposta ghswitch nella cartella Applicazioni e riaprilo da lì per poterlo attivare."), "bad")],
      toggleSwitch(t("ghswitch attivo"), active, state.busy.has("active") || (!active && (!accounts.length || settings.movable)), setActive)),
      setting(t("Apri al login"), p(t("Tiene ghswitch nella barra in alto. I controlli su commit e push funzionano anche quando l'app è chiusa."), "soft"),
        toggleSwitch(t("Apri al login"), settings.autostart, state.busy.has("settings"), (on) => change("set_autostart", { on }))),
      setting(t("Togli le AI dagli autori"), p(t("Toglie dai commit nuovi le firme di Claude, Codex, Copilot e simili, così non compaiono tra gli autori su GitHub. Per quelli già fatti apri il progetto e premi «Correggi i commit…»."), "soft"),
        toggleSwitch(t("Togli le AI dagli autori"), settings.no_ai, state.busy.has("settings"), (on) => change("set_no_ai", { on }).then(loadOverview).then(render)))),
    el("section", { class: "section group" }, setting(t("Lingua"), null, popup(languageSelect()))),
    el("section", { class: "section group" },
      setting(t("Dove cercare i progetti"), !settings.roots.length && p(t("In tutta la tua cartella ({folder}).", { folder: settings.home }), "soft text"), btn(t("Aggiungi cartella"), pick)),
      settings.roots.map((path) => el("div", { class: "folder", key: path }, place("folder"),
        el("span", { class: "grow", textContent: path, title: path }),
        btn(t("Togli"), async () => { await change("remove_root", { path }); scan(); })))),
    settings.hidden.length + settings.hidden_repos.length > 0 && el("section", { class: "section group" },
      setting(t("Tolti dall'elenco"), p(t("Non li mostro, ma sono ancora al loro posto."), "soft")),
      settings.hidden.map((path) => el("div", { class: "folder", key: path }, place("folder"), el("span", { class: "grow", textContent: path, title: path }),
        btn(t("Rimetti"), async () => { await change("hide_project", { path, hidden: false }); scan(); }))),
      settings.hidden_repos.map((repo) => el("div", { class: "folder", key: repo }, place("cloud"), el("span", { class: "grow", textContent: repo, title: repo }),
        btn(t("Rimetti"), () => change("hide_repo", { repo, hidden: false }))))),
    el("section", { class: "section group" },
      setting(t("Regole per tutte le AI"), p(t("Cosa può andare online, cosa va chiesto e cosa mai, in ogni progetto. Le stesse per Claude, Codex, ChatGPT, Muse e le altre. Quelle di un solo progetto sono nella sua scheda."), "soft"), btn(t("Regole…"), () => editRules(null)))),
    el("section", { class: "section group" },
      setting(t("Agenti AI"), p(t("Collega il tuo agente e chiedi a parole: trovare incongruenze, fare commit, push e pull con l'account giusto. Quello che guarda arriva al suo servizio. Non vede i token, e non può eliminare, rendere pubblico o approvare segreti: quello resta a te."), "soft"),
        btn(t("Altri agenti…"), otherAgent)),
      settings.agents.map((a) => el("div", { class: "folder", key: a.id }, avatar(a.name), el("span", { class: "grow", textContent: AGENT_NAMES()[a.id] || a.name }),
        a.state === "on" && el("span", { class: "state" }, icon("check", "ok"), el("span", { class: "ok", textContent: t("Collegato") })),
        a.state === "missing" ? el("span", { class: "soft", textContent: t("Non trovato su questo computer") })
          : a.state === "on" ? btn(t("Scollega"), () => change("connect_agent", { id: a.id, on: false }))
          : btn(a.state === "old" ? t("Ricollega") : t("Collega"), async () => {
            let done = false;
            await run("settings", async () => { await invoke("connect_agent", { id: a.id, on: true }); done = true; await loadSettings(); });
            if (done) toast(t("Collegato. Chiudi e riapri {name} per usarlo.", { name: a.name }));
          }, "tint")))),
    el("div", { class: "version" }, branch("logo", "logo"), el("span", { textContent: `ghswitch ${settings.version}` }))];
}

// ------------------------------------------------------------ regole per le AI

const UPLOADS = (everywhere) => [
  ["auto", everywhere ? t("Repo privato: chiedi la prima volta. Pubblico: sempre") : t("Come per tutti i progetti")],
  ["ask", t("Chiedi sempre")], ["free", t("Senza chiedere")], ["never", t("Le AI non possono caricare")]];

/** Le regole di un progetto; senza progetto, quelle per tutti. */
async function editRules(x) {
  const path = x ? x.path : null;
  let now;
  try { now = await invoke("rules", { path }); } catch (err) { showError(err); return; }
  const uploads = el("select", {}, UPLOADS(!x).map(([v, text]) => el("option", { value: v, textContent: text })));
  uploads.value = now.uploads;
  const lines = (list, example) => el("textarea", { rows: 5, value: list.join("\n"), placeholder: example, spellcheck: false });
  const never = lines(now.never, "clienti/\n*.psd"), asked = lines(now.ask, "docs/"), fine = lines(now.fine, "public/*.png");
  const note = el("textarea", { rows: 3, value: now.note, placeholder: t("Per esempio: i nomi dei clienti non devono comparire online.") });
  const split = (area) => area.value.split("\n");
  const forgotten = x && now.open_repos.length + now.approvals > 0 && el("div", { class: "row" },
    p(now.open_repos.length ? t("Le AI caricano già su {repos}. File approvati: {n}.", { repos: now.open_repos.join(", "), n: now.approvals }) : t("File approvati: {n}.", { n: now.approvals }), "soft text"),
    btn(t("Torna a chiedere"), async (e) => {
      try { await invoke("forget_approvals", { path }); e.target.parentNode.replaceChildren(p(t("Da adesso ghswitch te lo richiede."), "ok")); } catch (err) { toast(String(err)); }
    }));
  const saved = await ask({
    title: x ? t("Regole per le AI in {name}", { name: x.name }) : t("Regole per tutte le AI"), action: t("Salva"), wide: true,
    body: [
      p(x ? t("Si aggiungono a quelle per tutti i progetti. Ogni AI collegata le legge, e ghswitch le fa rispettare anche se le ignora.") : t("Valgono in ogni progetto. Ogni AI collegata le legge, e ghswitch le fa rispettare anche se le ignora."), "soft"),
      field(t("Quando un'AI carica su GitHub"), uploads),
      p(t("Scrivi un file, una cartella o un tipo per riga.")),
      el("div", { class: "lists" }, field(t("Mai online"), never), field(t("Da chiedere se cambiano"), asked), field(t("Vanno bene"), fine)),
      field(t("Cosa devono sapere le AI"), note),
      forgotten].filter(Boolean),
    submit: () => invoke("save_rules", { path, rules: { uploads: uploads.value, never: split(never), ask: split(asked), fine: split(fine), note: note.value } }).then(() => true),
  });
  if (saved) toast(t("Regole salvate"));
}

// ------------------------------------------------------------ attività

async function loadActivity() {
  try { state.activity = await invoke("activity"); } catch (err) { showError(err); }
  if (state.page === "activity") render();
}

const nameOf = (path) => path.split(/[\\/]/).pop().trim();
/** Un fatto in una frase, e il colore se c'è da guardarci. */
function told(e) {
  const v = { about: e.about, n: e.files.length + e.more };
  if (e.what === "commit") return e.outcome === "unchecked" ? [t("Commit saltando i controlli: {about}", v), "warn"] : [t("Commit: {about}", v)];
  if (e.what === "push") return e.outcome === "unconfirmed" ? [t("Caricamento su {about}, arrivo non confermato", v), "soft"] : [e.about ? t("Caricato su {about}", v) : t("Commit già online sostituiti")];
  if (e.what === "skipped_push") return [t("Caricato su {about} saltando i controlli", v), "warn"];
  if (e.what === "answer") {
    const upload = !["commit", "push"].includes(e.about);
    if (e.outcome === "ok") return [upload ? t("Hai approvato il caricamento su {about}", v) : t("Hai approvato {n} file da controllare", v)];
    if (e.outcome === "removed") return [t("Hai tolto da git {n} file", v)];
    if (e.outcome === "no_answer") return [t("Fermato: non hai risposto"), "soft"];
    return [upload ? t("Caricamento su {about} rifiutato", v) : t("Hai fermato il {about}", v), "soft"];
  }
  const names = {
    back_up: t("Backup"), set_account: t("Account scelto"), fix_email: t("Email corretta"), use_https: t("Passato a HTTPS"), pull: t("Pull"),
    create_branch: t("Ramo creato"), switch_branch: t("Ramo cambiato"), merge_branch: t("Ramo unito"), resolve_conflict: t("Conflitto deciso"), finish_merge: t("Unione chiusa"),
    put_on_github: t("Repo creato"), link_to_repo: t("Collegato a un repo"), suggest_rule: t("Regola proposta"), hide_project: t("Tolto dall'elenco"), unhide_project: t("Rimesso nell'elenco"),
  };
  const text = [names[e.what] || e.what, e.about].filter(Boolean).join(": ");
  if (e.outcome === "refused") return [t("{what}, rifiutato", { what: text }), "soft"];
  return e.outcome === "failed" ? [t("{what}, non riuscito", { what: text }), "bad"] : [text];
}
const whoDid = (e) => e.agent || (e.what === "skipped_push" ? t("Non si sa chi") : t("Tu"));

function showFact(e) {
  const facts = [[t("Chi"), whoDid(e)], [t("Quando"), new Date(e.when * 1000).toLocaleString(language.code)], [t("Progetto"), e.project],
    e.why && [t("Motivo"), e.why], e.commit && [t("Commit"), e.commit.slice(0, 10)]].filter(Boolean);
  return ask({
    title: told(e)[0], action: t("Chiudi"), notice: true, wide: true,
    body: [el("div", { class: "group" }, facts.map(([name, text]) => el("div", { class: "fact" }, el("span", { textContent: name }), el("span", { textContent: text })))),
      e.files.length > 0 && el("ul", { class: "files" }, e.files.map((f) => el("li", { textContent: f })), e.more > 0 && el("li", { class: "soft", textContent: t("e altri {more}", { more: e.more }) })),
      (e.outcome === "unchecked") && p(t("I controlli di ghswitch non sono passati di qui: guarda i file e, se c'è qualcosa che non doveva andare online, toglilo."), "warn")].filter(Boolean),
  });
}

function activityPage() {
  const all = state.activity || [];
  const agents = [...new Set(all.map((e) => e.agent).filter(Boolean))].sort();
  const select = el("select", { "aria-label": t("Mostra"), onmousedown: () => { choosing = true; }, onblur: chosen, onkeydown: chosen, onchange: () => { choosing = false; state.activityFilter = select.value; render(); } },
    [["ai", t("Tutte le AI")], ...agents.map((a) => [`a:${a}`, a]), ["all", t("Anche i miei")]].map(([v, text]) => el("option", { value: v, textContent: text })));
  select.value = state.activityFilter;
  const head = pageHead(t("Attività"), popup(select), refreshButton("reread", false, loadActivity));
  if (!state.activity) return [head, empty(place("list"), t("Leggo il registro"))];
  const wanted = (e) => state.activityFilter === "all" || (state.activityFilter === "ai" ? e.agent || e.outcome === "unchecked" : `a:${e.agent}` === state.activityFilter);
  const list = all.filter(wanted);
  if (!list.length) return [head, empty(place("list"), t("Ancora niente"), t("Qui trovi quello che fanno le AI nei tuoi progetti: commit, caricamenti, con il motivo e la tua risposta. Il registro parte da questa versione."))];
  const days = new Map();
  for (const e of list) {
    const d = new Date(e.when * 1000).toLocaleDateString(language.code, { weekday: "long", day: "numeric", month: "long" });
    if (!days.has(d)) days.set(d, []);
    days.get(d).push(e);
  }
  return [head, ...[...days].map(([d, facts]) => el("section", { class: "section" }, el("header", {}, el("h2", { textContent: d })),
    el("ul", { class: "group" }, facts.map((e) => {
      const [text, cls = ""] = told(e);
      const time = new Date(e.when * 1000).toLocaleTimeString(language.code, { hour: "2-digit", minute: "2-digit" });
      return el("li", { class: "bar" }, el("button", { type: "button", class: "open", id: `fact:${e.when}:${e.what}:${e.commit || e.about}`, onclick: () => showFact(e) },
        el("span", { class: "avatar", "aria-hidden": "true", textContent: [...whoDid(e)][0] }),
        el("span", { class: "names" }, el("span", { class: `name ${cls}`, textContent: text, title: text }),
          el("span", { class: "sub", textContent: [whoDid(e), nameOf(e.project), e.why].filter(Boolean).join(", ") })),
        el("span", { class: "todo", textContent: time }), icon("chevron", "turn")));
    }))))];
}

// ------------------------------------------------------------ backup

async function loadBackups() {
  try { state.backups = await invoke("backups"); } catch (err) { showError(err); }
  if (state.page === "backup") render();
}

const size = (bytes) => {
  const units = ["byte", "KB", "MB", "GB", "TB"];
  let n = 0;
  while (bytes >= 1000 && n < units.length - 1) { bytes /= 1000; n += 1; }
  return `${bytes.toLocaleString(language.code, { maximumFractionDigits: n > 2 ? 1 : 0 })} ${units[n]}`;
};

async function chooseBackup() {
  const path = await invoke("choose_folder", { title: t("Dove salvo i backup?") }).catch(showError);
  if (typeof path !== "string") return;
  await run("backup-place", () => invoke("choose_backup", { path }));
  loadBackups();
}

/** Prima di mandare password fuori dal computer si chiede, una volta per destinazione. `false`: lascia stare. */
async function settleSecrets(list) {
  const { away, secrets } = state.backups.place;
  if (!away || secrets !== null) return true;
  const found = [];
  for (const x of list) for (const f of (await invoke("backup_plan", { path: x.path, sizes: false })).secrets) found.push(`${x.name}/${f}`);
  if (!found.length) return true;
  const option = (value, text) => el("label", { class: "check" }, el("input", { type: "radio", name: "secrets", value, required: true }), el("span", { textContent: text }));
  const form = el("fieldset", {}, option("no", t("Lasciali fuori dal backup")), option("yes", t("Copiali: chi entra in quel posto li può leggere")));
  return await ask({
    title: t("Ci sono file con password o chiavi"), action: t("Continua"),
    body: [p(t("La cartella dei backup esce dal computer. Cosa faccio di questi file?")), el("ul", { class: "files" }, found.slice(0, 50).map((f) => el("li", { textContent: f })), found.length > 50 && el("li", { class: "soft", textContent: t("e altri {more}", { more: found.length - 50 }) })), form],
    submit: async () => { await invoke("backup_secrets", { on: form.querySelector(":checked").value === "yes" }); return true; },
  }) === true;
}

async function backUp(list) {
  if (state.copying) return;
  state.copying = { path: null, at: 0, total: 0 };
  render();
  const problems = [];
  let copied = 0, stopped = false;
  try {
    if (!await settleSecrets(list)) return;
    for (const x of list) {
      if (stopped || state.copying.stop) break;
      Object.assign(state.copying, { path: x.path, at: 0, total: 0 });
      render();
      try {
        const r = await invoke("back_up", { path: x.path });
        copied += 1;
        if (r.failed.length) problems.push(t("{name}: {n} file non copiati", { name: x.name, n: r.failed.length }), ...r.failed.slice(0, 20));
      } catch (err) {
        if (state.copying.stop) break;
        problems.push(`${x.name}: ${err}`);
        state.backups = await invoke("backups");
        stopped = !state.backups.place.available;
      }
    }
    if (problems.length) ask({ title: t("Il backup non è completo"), action: "OK", notice: true, wide: true, body: [p(problems.join("\n"), "text")] });
    else toast(state.copying.stop ? t("Backup fermato: la prossima volta riparte da lì") : copied === 1 ? t("Backup fatto") : t("Backup fatto di {n} progetti", { n: copied }));
  } catch (err) {
    showError(err);
  } finally {
    state.copying = null;
    loadBackups();
    render();
  }
}

/** Quanto pesa e cosa resta fuori. */
async function backupDetails(x) {
  let plan;
  await run(`plan:${x.path}`, async () => { plan = await invoke("backup_plan", { path: x.path, sizes: true }); });
  if (!plan) return;
  const boxes = plan.rebuildable.map((r) => {
    const box = el("input", { type: "checkbox", checked: r.included });
    return [r, box, el("label", { class: "check" }, box, el("span", { textContent: r.path }), el("span", { class: "soft", textContent: size(r.bytes) }))];
  });
  await ask({
    title: t("Backup di {name}", { name: x.name }), action: t("Salva"), wide: true,
    body: [p(t("Copio {n} file, {size}: tutto il progetto, anche quello che non è su GitHub, e la cronologia. Le versioni di prima e i file cancellati restano nel backup 30 giorni.", { n: plan.files, size: size(plan.bytes) }), "text"),
      plan.secrets.length > 0 && p(t("File con password o chiavi: {files}", { files: plan.secrets.slice(0, 10).join(", ") }), "soft text"),
      boxes.length > 0 && p(t("Queste cartelle si possono ricreare e restano fuori. Spunta quelle che vuoi copiare lo stesso.")),
      boxes.length > 0 && el("ul", { class: "files" }, boxes.map(([, , label]) => el("li", {}, label)))].filter(Boolean),
    submit: async () => {
      for (const [r, box] of boxes) if (box.checked !== r.included) await invoke("backup_include", { path: x.path, folder: r.path, on: box.checked });
      return true;
    },
  });
}

function backupPage() {
  const b = state.backups, list = state.projects || [], now = state.copying;
  const ready = b?.place.available && list.length > 0;
  const head = pageHead(t("Backup"),
    now ? btn(now.stop ? t("Mi fermo…") : t("Ferma"), () => { now.stop = true; invoke("stop_backup"); render(); })
      : ready && btn(t("Backup di tutti"), () => backUp(list), "primary"));
  if (!b) return [head];
  const { dest, available, away, same_disk, secrets } = b.place;
  if (!dest) {
    return [head, empty(place("box"), t("Una copia di tutto, anche di quello che non è su GitHub"),
      t("Scegli un disco esterno, un server collegato dal Finder, iCloud Drive, oppure la cartella di Google Drive o Dropbox, se hai la loro app."), btn(t("Scegli dove…"), chooseBackup, "primary"))];
  }
  const top = el("section", { class: "section group" },
    el("div", { class: "setting" }, el("div", {}, el("h2", { textContent: t("Dove") }), p(dest, "soft text"),
      !available && p(t("Adesso non la trovo: collega il disco o il server."), "bad"),
      same_disk && p(t("È sullo stesso disco dei progetti: se si rompe il Mac perdi anche il backup."), "warn")),
    available && btn(t("Mostra cartella"), () => invoke("show_backup", { path: null }).catch(showError)), Object.assign(btn(t("Cambia…"), chooseBackup), { disabled: Boolean(now) })),
    away && el("div", { class: "setting" }, el("div", {}, el("h2", { textContent: t("Copia anche password e chiavi") }), p(t("Questa cartella esce dal computer. I file .env, le chiavi e simili ci vanno solo se vuoi tu."), "soft")),
      toggleSwitch(t("Copia anche password e chiavi"), secrets === true, Boolean(now), (on) => run("backup-place", () => invoke("backup_secrets", { on })).then(loadBackups))));
  if (!list.length) return [head, top, empty(place("folder"), t("Cerco i progetti"))];
  const rows = list.map((x) => {
    const done = b.done[x.path];
    const mine = now?.path === x.path;
    const text = mine ? (now.total ? t("Copio: {at} di {total} file", { at: now.at.toLocaleString(language.code), total: now.total.toLocaleString(language.code) }) : t("Guardo cosa è cambiato…"))
      : !done ? t("Mai fatto") : [t("Fatto {when}", { when: ago(done.when) }), done.failed > 0 && t("file non copiati: {n}", { n: done.failed }), done.secrets_out > 0 && t("file con password lasciati fuori: {n}", { n: done.secrets_out })].filter(Boolean).join(", ");
    return el("li", { key: x.path }, place("folder"),
      el("span", { class: "names" }, el("span", { class: "name", textContent: x.name, title: x.path }), el("span", { class: `sub ${done?.failed && !mine ? "warn" : ""}`, textContent: text })),
      done && available && btn(t("Mostra copia"), () => invoke("show_backup", { path: x.path }).catch(showError)),
      Object.assign(btn(state.busy.has(`plan:${x.path}`) ? t("Attendi…") : t("Cosa copio…"), () => backupDetails(x)), { disabled: Boolean(now) || state.busy.has(`plan:${x.path}`) }),
      Object.assign(btn(t("Backup"), () => backUp([x]), "tint"), { disabled: Boolean(now) || !available }));
  });
  return [head, top, el("ul", { class: "group table" }, rows)];
}

// ------------------------------------------------------------ cornice

/** Una volta all'avvio e poi ogni giorno. Se non si riesce a sapere, non si dice niente. */
let newVersion = null;
async function checkVersion() {
  try { newVersion = await invoke("new_version"); } catch { return; }
  if (newVersion) render();
}
setInterval(checkVersion, 24 * 3600 * 1000);
const versionNotice = () => newVersion && el("div", { class: "notice" }, branch("logo"), p(t("È uscita la versione {version} di ghswitch.", { version: newVersion.version })),
  btn(t("Più tardi"), () => { newVersion = null; render(); }), btn(t("Vai a scaricarla"), () => invoke("open_download", { page: newVersion.page }).catch(showError), "primary"));

function notices() {
  return [versionNotice(), ...warnings()].filter(Boolean);
}
function warnings() {
  const { accounts, active, repairs } = state.overview;
  if (!accounts.length || state.page === "accounts" && state.adding) return [];
  if (!active && state.page !== "settings") {
    return [el("div", { class: "notice" }, icon("warning"), p(t("ghswitch non è attivo: git usa i suoi account di sempre.")), btn(t("Attiva"), () => setActive(true), "primary"))];
  }
  if (repairs.length) {
    return [el("div", { class: "notice problem" }, icon("warning"), el("div", {}, repairs.map((r) => p(r, "text"))),
      btn(t("Ripara"), () => run("repair", async () => { await invoke("repair"); await loadOverview(); toast(t("Riparato")); scan(); }), "primary"))];
  }
  return [];
}

const pages = { projects: projectsPage, github: githubPage, activity: activityPage, backup: backupPage, accounts: accountsPage, settings: settingsPage };

/** Riconosce lo stesso controllo dopo il ridisegno. */
const keyOf = (node) => [node.closest("[data-key]")?.dataset.key, node.tagName, node.id || node.getAttribute("aria-label") || node.textContent].join("|");

function render() {
  if (choosing && document.activeElement?.tagName === "SELECT") { renderLater = true; return; }
  choosing = renderLater = false;
  const { accounts, active, repairs } = state.overview;
  if (!accounts.length && state.page !== "settings") state.page = "accounts";
  for (const b of document.querySelectorAll("nav button")) {
    const here = b.dataset.page === state.page && b.id !== "status";
    if (here) b.setAttribute("aria-current", "page"); else b.removeAttribute("aria-current");
    if (b.id !== "status") b.disabled = !accounts.length && ["projects", "github", "activity", "backup"].includes(b.dataset.page);
  }
  const status = document.getElementById("status");
  status.textContent = repairs.length ? t("Da riparare") : active ? t("Attivo") : t("Non attivo");
  status.className = repairs.length ? "repair" : active ? "on" : "";

  // Ridisegnare non deve far perdere il punto in cui si sta scrivendo o leggendo.
  const focused = document.activeElement;
  const key = focused && focused !== document.body && focused !== main ? keyOf(focused) : null;
  const inForm = addForm && addForm.node.contains(focused) ? focused : null;
  const caret = focused && ["search", "textarea"].includes(focused.type) ? focused.selectionStart : null;
  const scroll = main.scrollTop;
  const lists = new Map([...main.querySelectorAll(".files")].map((n) => [n.dataset.key, n.scrollTop]));
  const [head, ...content] = pages[state.page]();
  main.replaceChildren(head, el("div", { class: "content" }, notices(), content));
  main.scrollTop = scroll;
  for (const n of main.querySelectorAll(".files")) n.scrollTop = lists.get(n.dataset.key) || 0;
  const back = inForm || (key && [...document.querySelectorAll("main button, main select, main input, main textarea")].find((n) => keyOf(n) === key));
  if (back) {
    back.focus({ preventScroll: true });
    if (caret !== null) back.setSelectionRange(caret, caret);
  }
}

function go(page) {
  if (state.page === "accounts" && page !== "accounts" && state.overview.accounts.length) closeAdd();
  state.page = page;
  render();
  main.scrollTop = 0;
  if (state.page === "projects" && !state.projects) scan();
  if (state.page === "github" && !state.repos) loadRepos();
  if (state.page === "activity") loadActivity();
  if (state.page === "backup") { loadBackups(); if (!state.projects) scan(); }
  if (state.page === "accounts") checkTokens();
  if (state.page === "settings") loadSettings();
}

for (const b of document.querySelectorAll("nav button")) {
  b.onclick = () => go(b.dataset.page);
  if (b.dataset.icon) b.prepend(place(b.dataset.icon));
}
listen("page", (e) => go(e.payload));
listen("problem", (e) => showError(e.payload));
listen("changed", scan);
listen("backup", ({ payload: [path, at, total] }) => {
  if (state.copying?.path !== path) return;
  Object.assign(state.copying, { at, total });
  if (state.page === "backup") render();
});
/* Tornando all'app dopo aver lavorato altrove, modifiche e commit devono essere quelli di adesso. */
let lastLook = Date.now();
addEventListener("focus", () => {
  if (state.page === "activity") loadActivity();
  if (state.page !== "projects" || !state.projects || Date.now() - lastLook < 5000) return;
  lastLook = Date.now();
  scan();
});
addEventListener("keydown", (e) => {
  if ((e.metaKey || e.ctrlKey) && e.key === "f") { const s = main.querySelector("input[type=search]"); if (s) { e.preventDefault(); s.focus(); } }
});

onLanguage = () => { day = new Intl.RelativeTimeFormat(language.code, { numeric: "auto" }); };

invoke("language").then(useLanguage).then(loadOverview).then(() => go(state.overview.accounts.length ? "projects" : "accounts")).then(() => { loadSettings(); checkVersion(); });
