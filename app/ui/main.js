"use strict";

// Works inside Tauri; outside it (opening index.html in a browser) a small
// fake backend lets you look at the UI.
const tauri = window.__TAURI__;
const invoke = tauri ? tauri.core.invoke : fakeInvoke;
const listen = tauri ? tauri.event.listen : () => Promise.resolve();

const $ = (sel) => document.querySelector(sel);

const CONFLICTS = [
  ["ask", "Chiedi cosa fare"],
  ["rename", "Tieni entrambi (rinomina)"],
  ["skip", "Salta"],
  ["overwrite-if-newer", "Sovrascrivi se più recente"],
  ["overwrite", "Sovrascrivi sempre"],
];

const STATUS_LABEL = {
  queued: "In coda",
  held: "Trattenuto",
  running: "In corso",
  paused: "In pausa",
  done: "Completato",
  failed: "Con errori",
  cancelled: "Annullato",
};

let queue = { jobs: [], paused: false, overall: null };
let dragId = null;

// ------------------------------------------------------------ formatting

function fmtBytes(n) {
  if (!n) return "0 B";
  const u = ["B", "KB", "MB", "GB", "TB"];
  let i = 0;
  while (n >= 1024 && i < u.length - 1) { n /= 1024; i++; }
  return `${n.toFixed(n < 10 && i > 0 ? 1 : 0).replace(".", ",")} ${u[i]}`;
}

function fmtTime(s) {
  if (s == null) return "";
  if (s < 60) return `${s} s`;
  const m = Math.floor(s / 60), r = s % 60;
  if (m < 60) return `${m} min ${r.toString().padStart(2, "0")} s`;
  return `${Math.floor(m / 60)} h ${(m % 60).toString().padStart(2, "0")} min`;
}

function baseName(p) {
  const parts = p.replace(/[\\/]+$/, "").split(/[\\/]/);
  return parts[parts.length - 1] || p;
}

function jobTitle(job) {
  const first = baseName(job.sources[0] || "");
  const more = job.sources.length - 1;
  return more > 0 ? `${first} e altri ${more}` : first;
}

function fillConflictSelect(sel, value) {
  if (!sel.options.length) {
    for (const [v, label] of CONFLICTS) sel.add(new Option(label, v));
  }
  if (value) sel.value = value;
}

// ------------------------------------------------------------ rendering

const rows = new Map(); // id -> <li>

function render() {
  const list = $("#jobs");
  const ids = new Set(queue.jobs.map((j) => j.id));
  for (const [id, el] of rows) {
    if (!ids.has(id)) { el.remove(); rows.delete(id); }
  }
  queue.jobs.forEach((job, index) => {
    let el = rows.get(job.id);
    if (!el) { el = createRow(job.id); rows.set(job.id, el); }
    updateRow(el, job, index);
    if (list.children[index] !== el) list.insertBefore(el, list.children[index] || null);
  });

  $("#empty").hidden = queue.jobs.length > 0;

  const pending = queue.jobs.filter((j) => !["done", "failed", "cancelled"].includes(j.status));
  const active = queue.jobs.filter((j) => j.status === "running");
  let summary = "Nessun trasferimento in coda";
  if (pending.length) {
    const speed = active.reduce((a, j) => a + j.bytesPerSec, 0);
    summary = `${pending.length} ${pending.length === 1 ? "job" : "job"} da completare`;
    if (active.length) summary += ` · ${fmtBytes(speed)}/s`;
    if (queue.paused) summary += " · coda in pausa";
  } else if (queue.jobs.length) {
    summary = "Tutti i job sono conclusi";
  }
  $("#summary").textContent = summary;
  $("#overall-fill").style.width = queue.overall == null ? "0" : `${(queue.overall * 100).toFixed(1)}%`;
  $("#btn-pause-all").textContent = queue.paused ? "Riprendi coda" : "Pausa coda";
  $("#btn-clear").disabled = !queue.jobs.some((j) => ["done", "failed", "cancelled"].includes(j.status));
}

function createRow(id) {
  const el = $("#tpl-job").content.firstElementChild.cloneNode(true);
  el.dataset.id = id;
  const act = (a) => () => invoke("job_action", { id, action: a }).then(refresh);
  el.querySelector(".b-pause").onclick = act("pause");
  el.querySelector(".b-resume").onclick = act("resume");
  el.querySelector(".b-cancel").onclick = act("cancel");
  el.querySelector(".b-remove").onclick = act("remove");
  el.querySelector(".b-retry").onclick = act("retry");
  el.querySelector(".b-up").onclick = () => moveBy(id, -1);
  el.querySelector(".b-down").onclick = () => moveBy(id, +1);
  el.querySelector(".dest").onclick = (e) => {
    e.preventDefault();
    invoke("open_folder", { path: e.currentTarget.textContent });
  };
  const sel = el.querySelector(".conflict");
  fillConflictSelect(sel);
  sel.onchange = () => invoke("set_job_conflict", { id, conflict: sel.value }).then(refresh);

  // Reorder by dragging the handle.
  const handle = el.querySelector(".handle");
  handle.addEventListener("dragstart", (e) => {
    dragId = id;
    el.classList.add("dragging");
    e.dataTransfer.effectAllowed = "move";
    e.dataTransfer.setData("text/plain", String(id));
    e.dataTransfer.setDragImage(el, 20, 20);
  });
  handle.addEventListener("dragend", () => {
    dragId = null;
    el.classList.remove("dragging");
    clearDropMarks();
  });
  el.addEventListener("dragover", (e) => {
    if (dragId == null || dragId === id) return;
    e.preventDefault();
    const after = e.offsetY > el.offsetHeight / 2;
    clearDropMarks();
    el.classList.add(after ? "drop-after" : "drop-before");
  });
  el.addEventListener("drop", (e) => {
    if (dragId == null) return;
    e.preventDefault();
    const after = el.classList.contains("drop-after");
    clearDropMarks();
    const ids = queue.jobs.map((j) => j.id).filter((x) => x !== dragId);
    let target = ids.indexOf(id) + (after ? 1 : 0);
    invoke("move_job", { id: dragId, index: target }).then(refresh);
  });
  return el;
}

function clearDropMarks() {
  document.querySelectorAll(".drop-before, .drop-after").forEach((n) => n.classList.remove("drop-before", "drop-after"));
}

function moveBy(id, delta) {
  const i = queue.jobs.findIndex((j) => j.id === id);
  if (i < 0) return;
  invoke("move_job", { id, index: Math.max(0, i + delta) }).then(refresh);
}

function updateRow(el, job, index) {
  const s = job.status;
  const finished = ["done", "failed", "cancelled"].includes(s);
  el.className = `job ${s}${finished ? " finished" : ""}${s === "running" && job.phase === "scanning" ? " scanning" : ""}`;
  el.querySelector(".kind").textContent = job.kind === "move" ? "Sposta" : "Copia";
  const title = el.querySelector(".title");
  title.textContent = jobTitle(job);
  title.title = job.sources.join("\n");
  const chip = el.querySelector(".chip");
  chip.className = `chip ${s}`;
  if (job.question) chip.className = "chip asking";
  chip.textContent = job.question ? "Domanda in attesa" : s === "running" && job.phase === "scanning" ? "Analisi…" : s === "running" && job.phase === "cleaning" ? "Pulizia origine…" : STATUS_LABEL[s];
  el.querySelector(".dest").textContent = job.dest;

  const pct = job.totalBytes > 0 ? (job.bytesDone / job.totalBytes) * 100 : s === "done" ? 100 : 0;
  el.querySelector(".fill").style.width = `${Math.min(100, pct).toFixed(1)}%`;

  const started = job.totalFiles > 0 || job.filesDone > 0;
  el.querySelector(".files").textContent = started ? `${job.filesDone} di ${job.totalFiles} file` + (job.filesSkipped ? ` (${job.filesSkipped} saltati)` : "") : "";
  el.querySelector(".bytes").textContent = job.totalBytes ? `${fmtBytes(job.bytesDone)} di ${fmtBytes(job.totalBytes)}` : "";
  el.querySelector(".speed").textContent = s === "running" && job.bytesPerSec > 0 ? `${fmtBytes(job.bytesPerSec)}/s` : "";
  el.querySelector(".eta").textContent = s === "running" && job.etaSecs != null ? `mancano ${fmtTime(job.etaSecs)}` : "";
  el.querySelector(".current").textContent = job.status === "running" || job.status === "paused" ? job.current : "";

  const fails = el.querySelector(".failures");
  fails.hidden = job.failureCount === 0;
  if (job.failureCount) {
    fails.querySelector("summary").textContent = `${job.failureCount} ${job.failureCount === 1 ? "elemento non trasferito" : "elementi non trasferiti"}`;
    const key = `${job.failureCount}`;
    if (fails.dataset.key !== key) {
      fails.dataset.key = key;
      const ul = fails.querySelector("ul");
      ul.replaceChildren(...job.failures.map((f) => {
        const li = document.createElement("li");
        const b = document.createElement("b");
        b.textContent = f.path;
        li.append(b, `: ${f.error}`);
        return li;
      }));
    }
  }

  const sel = el.querySelector(".conflict");
  const editable = s === "queued" || s === "held";
  sel.hidden = !editable;
  if (document.activeElement !== sel) fillConflictSelect(sel, job.conflict);

  const show = (cls, on) => { el.querySelector(cls).hidden = !on; };
  show(".b-pause", s === "running" || s === "queued");
  el.querySelector(".b-pause").textContent = s === "queued" ? "Trattieni" : "Pausa";
  el.querySelector(".b-pause").title = s === "queued" ? "Non avviare finché non lo riprendi" : "Metti in pausa";
  show(".b-resume", s === "paused" || s === "held");
  show(".b-retry", s === "failed" || s === "cancelled");
  show(".b-cancel", !finished);
  show(".b-up", !finished);
  show(".b-down", !finished);
  el.querySelector(".b-up").disabled = index === 0;
  el.querySelector(".b-down").disabled = index === queue.jobs.length - 1;
  el.querySelector(".b-remove").title = finished ? "Togli dalla lista" : "Annulla e togli dalla lista";
}

async function refresh() {
  queue = await invoke("get_queue");
  if (dragId == null) render();
  showQuestion();
}

// ------------------------------------------------------------ conflict question

let askingId = null;

function fmtDate(secs) {
  return secs == null ? "—" : new Date(secs * 1000).toLocaleString("it-IT", { dateStyle: "short", timeStyle: "medium" });
}

function dirName(p) {
  const i = Math.max(p.lastIndexOf("\\"), p.lastIndexOf("/"));
  return i > 0 ? p.slice(0, i) : p;
}

/// Shows the first job's question, one at a time.
function showQuestion() {
  const dlg = $("#dlg-ask");
  const job = queue.jobs.find((j) => j.question);
  if (!job) {
    if (dlg.open) dlg.close("gone");
    askingId = null;
    return;
  }
  if (dlg.open && askingId === job.id && dlg.dataset.dest === job.question.dest) return;
  const q = job.question;
  askingId = job.id;
  dlg.dataset.dest = q.dest;
  dlg.querySelector(".ask-job").textContent = `${job.kind === "move" ? "Sposta" : "Copia"}: ${jobTitle(job)} → ${job.dest}`;
  dlg.querySelector(".ask-name").textContent = baseName(q.dest);
  dlg.querySelector(".ask-dir").textContent = dirName(q.dest);
  const newer = q.srcModified != null && q.destModified != null ? (q.srcModified > q.destModified ? " (più recente)" : q.srcModified < q.destModified ? " (più vecchio)" : "") : "";
  dlg.querySelector(".ask-src-size").textContent = fmtBytes(q.srcSize);
  dlg.querySelector(".ask-dest-size").textContent = fmtBytes(q.destSize);
  dlg.querySelector(".ask-src-date").textContent = fmtDate(q.srcModified) + newer;
  dlg.querySelector(".ask-dest-date").textContent = fmtDate(q.destModified);
  if (!dlg.open) {
    $("#ask-all").checked = false;
    dlg.showModal();
  }
}

// Esc must not leave the job waiting with no way back to the question.
$("#dlg-ask").addEventListener("cancel", (e) => e.preventDefault());
$("#dlg-ask").addEventListener("close", async () => {
  const dlg = $("#dlg-ask");
  const choice = dlg.returnValue;
  const id = askingId;
  askingId = null;
  if (id == null || choice === "gone" || !choice) return;
  try {
    if (choice === "cancel-job") await invoke("job_action", { id, action: "cancel" });
    else await invoke("answer_conflict", { id, choice, applyToAll: $("#ask-all").checked });
  } catch (err) {
    toast(String(err));
  }
  refresh();
});

// ------------------------------------------------------------ toast

let toastTimer;
function toast(msg) {
  const t = $("#toast");
  t.textContent = msg;
  t.hidden = false;
  clearTimeout(toastTimer);
  toastTimer = setTimeout(() => (t.hidden = true), 5000);
}

// ------------------------------------------------------------ new job dialog

let newSources = [];

function renderSources() {
  const ul = $("#new-sources");
  if (!newSources.length) {
    const li = document.createElement("li");
    li.className = "placeholder";
    li.textContent = "Nessun elemento. Aggiungi file o cartelle, o trascinali sulla finestra.";
    ul.replaceChildren(li);
    return;
  }
  ul.replaceChildren(...newSources.map((p, i) => {
    const li = document.createElement("li");
    const span = document.createElement("span");
    span.textContent = p;
    span.title = p;
    const del = document.createElement("button");
    del.type = "button";
    del.textContent = "✕";
    del.title = "Togli";
    del.onclick = () => { newSources.splice(i, 1); renderSources(); };
    li.append(span, del);
    return li;
  }));
}

async function openNewJob(sources = []) {
  newSources = [...sources];
  const settings = await invoke("get_settings");
  fillConflictSelect($("#new-conflict"), settings.defaultConflict);
  $("#new-error").hidden = true;
  $("#new-position").value = "end";
  renderSources();
  const dlg = $("#dlg-new");
  if (!dlg.open) dlg.showModal();
}

function addSources(paths) {
  for (const p of paths) if (!newSources.includes(p)) newSources.push(p);
  renderSources();
}

$("#btn-new").onclick = () => openNewJob();
$("#new-add-files").onclick = async () => addSources(await invoke("pick_files"));
$("#new-add-folders").onclick = async () => addSources(await invoke("pick_folders"));
$("#new-pick-dest").onclick = async () => {
  const d = await invoke("pick_folder");
  if (d) $("#new-dest").value = d;
};
$("#new-cancel").onclick = () => $("#dlg-new").close();
$("#form-new").onsubmit = async (e) => {
  e.preventDefault();
  try {
    await invoke("add_job", {
      kind: document.querySelector('input[name="kind"]:checked').value,
      sources: newSources,
      dest: $("#new-dest").value.trim(),
      conflict: $("#new-conflict").value,
      position: $("#new-position").value,
    });
    $("#dlg-new").close();
    refresh();
  } catch (err) {
    const p = $("#new-error");
    p.textContent = String(err);
    p.hidden = false;
  }
};

// ------------------------------------------------------------ toolbar & settings

$("#btn-pause-all").onclick = () => invoke("queue_action", { action: queue.paused ? "resume-all" : "pause-all" }).then(refresh);
$("#btn-clear").onclick = () => invoke("queue_action", { action: "clear-finished" }).then(refresh);

async function showShellStatus(st) {
  st = st || (await invoke("shell_status"));
  const p = $("#shell-status");
  if (!st.dllFound) {
    p.textContent = "Il file zcopier_shell.dll non è nella cartella del programma, quindi il menu contestuale non è disponibile.";
  } else if (st.installed) {
    p.textContent = "Attiva: trovi Zcopier nel menu del tasto destro e nel trascinamento col tasto destro. Su Windows 11 è sotto «Mostra altre opzioni».";
  } else {
    p.textContent = "Non attiva. Attivandola, Zcopier compare nel menu del tasto destro di Esplora risorse (solo per il tuo utente, senza permessi di amministratore).";
  }
  $("#shell-install").disabled = !st.dllFound || st.installed;
  $("#shell-remove").disabled = !st.dllFound || !st.installed;
}

$("#btn-settings").onclick = async () => {
  const s = await invoke("get_settings");
  fillConflictSelect($("#set-conflict"), s.defaultConflict);
  $("#set-parallel").value = String(s.maxParallel);
  $("#set-tray").checked = s.closeToTray;
  $("#set-autostart").checked = await invoke("get_autostart");
  $("#set-default").checked = await invoke("get_default_handler");
  $("#dlg-settings").showModal();
  showShellStatus();
};

async function saveSettings() {
  try {
    await invoke("set_settings", {
      settings: {
        defaultConflict: $("#set-conflict").value,
        maxParallel: Number($("#set-parallel").value),
        closeToTray: $("#set-tray").checked,
      },
    });
  } catch (err) {
    toast(String(err));
  }
}
$("#set-conflict").onchange = saveSettings;
$("#set-parallel").onchange = saveSettings;
$("#set-tray").onchange = saveSettings;
$("#set-autostart").onchange = async () => {
  const box = $("#set-autostart");
  try {
    box.checked = await invoke("set_autostart", { enabled: box.checked });
  } catch (err) {
    box.checked = !box.checked;
    toast(String(err));
  }
};

$("#set-default").onchange = async () => {
  const box = $("#set-default");
  try {
    box.checked = await invoke("set_default_handler", { enabled: box.checked });
    if (box.checked && !(await invoke("shell_status")).installed) toast("Attiva anche l'integrazione con Esplora risorse, altrimenti Windows non chiama Zcopier.");
  } catch (err) {
    box.checked = !box.checked;
    toast(String(err));
  }
};

for (const [btn, install] of [["#shell-install", true], ["#shell-remove", false]]) {
  $(btn).onclick = async () => {
    try {
      showShellStatus(await invoke("shell_install", { install }));
      toast(install ? "Integrazione attivata. Se non vedi le voci, riapri Esplora risorse." : "Integrazione disattivata.");
    } catch (err) {
      toast(String(err));
    }
  };
}

// ------------------------------------------------------------ close & events

$("#dlg-close").addEventListener("close", () => {
  if ($("#dlg-close").returnValue === "quit") invoke("quit");
});

listen("queue", (e) => {
  queue = e.payload;
  if (dragId == null) render();
  showQuestion();
});
listen("confirm-close", () => $("#dlg-close").showModal());
listen("error", (e) => toast(String(e.payload)));
listen("files-dropped", (e) => {
  document.body.classList.remove("drag-over");
  if ($("#dlg-new").open) addSources(e.payload);
  else openNewJob(e.payload);
});
if (tauri) {
  listen("tauri://drag-enter", () => document.body.classList.add("drag-over"));
  listen("tauri://drag-leave", () => document.body.classList.remove("drag-over"));
}

refresh();

// ------------------------------------------------------------ browser preview

function fakeInvoke(cmd) {
  if (cmd === "get_queue") {
    return Promise.resolve({
      version: 1, paused: false, maxParallel: 1, overall: 0.42,
      jobs: [
        { id: 1, kind: "copy", sources: ["C:\\Foto\\Vacanze 2026", "C:\\Foto\\Natale"], dest: "E:\\Backup\\Foto", conflict: "rename", status: "running", phase: "copying", totalFiles: 1840, totalBytes: 7.2e9, filesDone: 790, bytesDone: 3.1e9, filesSkipped: 0, current: "C:\\Foto\\Vacanze 2026\\IMG_2231.CR3", bytesPerSec: 412e6, etaSecs: 10, failures: [], failureCount: 0 },
        { id: 2, kind: "move", sources: ["D:\\Download\\iso"], dest: "F:\\Archivio", conflict: "ask", status: "queued", phase: "waiting", totalFiles: 0, totalBytes: 0, filesDone: 0, bytesDone: 0, filesSkipped: 0, current: "", bytesPerSec: 0, etaSecs: null, failures: [], failureCount: 0 },
        { id: 3, kind: "copy", sources: ["C:\\Progetti"], dest: "\\\\nas\\condivisa", conflict: "rename", status: "failed", phase: "finished", totalFiles: 12, totalBytes: 4e6, filesDone: 12, bytesDone: 4e6, filesSkipped: 1, current: "", bytesPerSec: 0, etaSecs: null, failures: [{ path: "C:\\Progetti\\db.lock", error: "Il file è in uso da un altro processo." }], failureCount: 1 },
      ],
    });
  }
  if (cmd === "get_default_handler") return Promise.resolve(false);
  if (cmd === "get_settings") return Promise.resolve({ defaultConflict: "ask", maxParallel: 1, closeToTray: true });
  if (cmd === "get_autostart") return Promise.resolve(false);
  if (cmd === "shell_status") return Promise.resolve({ dllFound: true, installed: false, dllPath: "" });
  if (cmd.startsWith("pick_")) return Promise.resolve(cmd === "pick_folder" ? null : []);
  return Promise.resolve(true);
}
