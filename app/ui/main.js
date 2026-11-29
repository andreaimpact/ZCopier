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
  renderQueuePanel(pending.length > 0);
  if (document.body.classList.contains("compact")) renderMini();
  $("#btn-pause-all").textContent = queue.paused ? "Riprendi coda" : "Pausa coda";
  $("#btn-clear").disabled = !queue.jobs.some((j) => ["done", "failed", "cancelled"].includes(j.status));
}

function pct(done, total) {
  return total > 0 ? Math.min(100, (done / total) * 100) : 0;
}

function fmtPct(p) {
  return `${Math.floor(p)}%`;
}

/// The bar for the whole queue, with its own elapsed and remaining time.
function renderQueuePanel(busy) {
  const panel = $("#qpanel");
  const q = queue;
  panel.hidden = !busy && q.elapsedSecs == null;
  if (panel.hidden) return;
  panel.classList.toggle("paused", !!q.paused);
  const p = busy ? (q.overall || 0) * 100 : 100;
  $("#overall-fill").style.width = `${p.toFixed(1)}%`;
  $("#q-pct").textContent = busy ? fmtPct(p) : "Completata";
  $("#q-bytes").textContent = busy && q.totalBytes ? `${fmtBytes(q.bytesDone)} di ${fmtBytes(q.totalBytes)}${q.etaPartial ? " finora" : ""}` : "";
  $("#q-speed").textContent = busy && q.bytesPerSec > 0 ? `${fmtBytes(q.bytesPerSec)}/s` : "";
  $("#q-elapsed").textContent = q.elapsedSecs != null ? `${busy ? "trascorso" : "durata"} ${fmtTime(q.elapsedSecs)}` : "";
  $("#q-eta").textContent = busy && q.etaSecs != null ? `${q.etaPartial ? "mancano almeno" : "mancano"} ${fmtTime(q.etaSecs)}` : "";
}

// ------------------------------------------------------------ icons

const ICONS = {
  plus: '<path d="M8 3v10M3 8h10"/>',
  pause: '<path d="M5.5 3.5v9M10.5 3.5v9"/>',
  play: '<path d="M5 3.2v9.6L12.5 8z" fill="currentColor" stroke="none"/>',
  stop: '<rect x="4" y="4" width="8" height="8" rx="1.2"/>',
  remove: '<path d="M4 4l8 8M12 4l-8 8"/>',
  up: '<path d="M4 10l4-4 4 4"/>',
  down: '<path d="M4 6l4 4 4-4"/>',
  retry: '<path d="M12.5 8a4.5 4.5 0 1 1-1.3-3.2M12.5 2.8v2.6H9.9"/>',
  expand: '<path d="M9.5 2.5h4v4M6.5 13.5h-4v-4M13.5 2.5L9 7M2.5 13.5L7 9"/>',
  gear: '<circle cx="8" cy="8" r="2.2"/><path d="M8 1.8v2M8 12.2v2M1.8 8h2M12.2 8h2M3.6 3.6l1.4 1.4M11 11l1.4 1.4M3.6 12.4L5 11M11 5l1.4-1.4"/>',
};

function icon(name) {
  return `<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">${ICONS[name]}</svg>`;
}

function setIcon(btn, name, title) {
  if (btn.dataset.icon !== name || !btn.firstChild) {
    btn.dataset.icon = name;
    btn.innerHTML = icon(name);
  }
  if (title) {
    btn.title = title;
    btn.setAttribute("aria-label", title);
  }
}

document.querySelectorAll(".ib[data-icon]").forEach((b) => { b.innerHTML = icon(b.dataset.icon); });

// ------------------------------------------------------------ compact view

const UNFINISHED = ["running", "paused", "queued", "held"];

function miniButton(name, title, onclick, cls = "") {
  const b = document.createElement("button");
  b.className = `ib ${cls}`;
  setIcon(b, name, title);
  b.onclick = onclick;
  return b;
}

function renderMini() {
  const q = queue;
  const pending = q.jobs.filter((j) => UNFINISHED.includes(j.status));
  const current = q.jobs.find((j) => j.status === "running") || q.jobs.find((j) => j.status === "paused");
  const running = q.jobs.filter((j) => j.status === "running").length;

  $("#mini-sum").textContent = pending.length
    ? `${pending.length} job da completare${running > 1 ? ` · ${running} in parallelo` : ""}${q.bytesPerSec > 0 ? ` · ${fmtBytes(q.bytesPerSec)}/s` : ""}`
    : q.jobs.length ? "Tutti i job sono conclusi" : "Coda vuota";
  setIcon($("#mini-pause-all"), q.paused ? "play" : "pause", q.paused ? "Riprendi coda" : "Pausa coda");

  // Whole queue.
  const busy = pending.length > 0;
  const total = busy ? (q.overall || 0) * 100 : q.elapsedSecs != null ? 100 : 0;
  $("#mini-total").classList.toggle("paused", !!q.paused);
  $("#mini-total-fill").style.width = `${total.toFixed(1)}%`;
  $("#mini-total-pct").textContent = busy ? fmtPct(total) : q.elapsedSecs != null ? "Completata" : "";
  const tm = [];
  if (busy && q.totalBytes) tm.push(`${fmtBytes(q.bytesDone)} di ${fmtBytes(q.totalBytes)}`);
  if (q.elapsedSecs != null) tm.push(`${busy ? "trascorso" : "durata"} ${fmtTime(q.elapsedSecs)}`);
  if (busy && q.etaSecs != null) tm.push(`${q.etaPartial ? "mancano almeno" : "mancano"} ${fmtTime(q.etaSecs)}`);
  $("#mini-total-meta").textContent = tm.join(" · ") || "Trascina qui file o cartelle, oppure usa +";

  // Job in progress.
  $("#mini-job").hidden = !current;
  if (current) {
    const j = current;
    $("#mini-job").classList.toggle("paused", j.status === "paused");
    $("#mini-job-title").textContent = `${j.kind === "move" ? "Sposta" : "Copia"} ${jobTitle(j)}`;
    $("#mini-job-title").title = `${j.sources.join("\n")}\n→ ${j.dest}`;
    const p = pct(j.bytesDone, j.totalBytes);
    const scanning = j.phase === "scanning";
    $("#mini-job-fill").style.width = scanning ? "0" : `${p.toFixed(1)}%`;
    $("#mini-job-pct").textContent = j.totalBytes ? fmtPct(p) : scanning ? "Analisi…" : "";
    const jm = [];
    if (j.question) jm.push("Domanda in attesa");
    if (j.status === "running" && j.bytesPerSec > 0) jm.push(`${fmtBytes(j.bytesPerSec)}/s`);
    if (j.elapsedSecs != null) jm.push(`trascorso ${fmtTime(j.elapsedSecs)}`);
    if (j.status === "running" && j.etaSecs != null) jm.push(`mancano ${fmtTime(j.etaSecs)}`);
    jm.push(`→ ${j.dest}`);
    $("#mini-job-meta").textContent = jm.join(" · ");
    const pb = $("#mini-job-pause");
    setIcon(pb, j.status === "paused" ? "play" : "pause", j.status === "paused" ? "Riprendi" : "Pausa");
    pb.onclick = () => invoke("job_action", { id: j.id, action: j.status === "paused" ? "resume" : "pause" }).then(refresh);
    $("#mini-job-cancel").onclick = () => invoke("job_action", { id: j.id, action: "cancel" }).then(refresh);
  }

  // The rest of the queue, collapsed by default.
  const rest = pending.filter((j) => j !== current);
  const doneCount = q.jobs.length - pending.length;
  $("#mini-queue").hidden = rest.length === 0 && doneCount === 0;
  $("#mini-queue-sum").textContent = `Coda: ${rest.length} ${rest.length === 1 ? "job rimanente" : "job rimanenti"}${doneCount ? ` · ${doneCount} conclusi` : ""}`;
  const key = JSON.stringify(rest.map((j) => [j.id, j.status, j.question ? 1 : 0]));
  const list = $("#mini-list");
  if (list.dataset.key !== key) {
    list.dataset.key = key;
    list.replaceChildren(...rest.map((j, i) => {
      const li = document.createElement("li");
      const k = document.createElement("span");
      k.className = "k";
      k.textContent = j.kind === "move" ? "Sposta" : "Copia";
      const t = document.createElement("span");
      t.className = "t";
      t.textContent = `${jobTitle(j)} → ${j.dest}`;
      t.title = `${j.sources.join("\n")}\n→ ${j.dest}`;
      const st = document.createElement("span");
      st.className = "st";
      st.textContent = j.question ? "Domanda" : STATUS_LABEL[j.status];
      const act = (a) => () => invoke("job_action", { id: j.id, action: a }).then(refresh);
      const up = miniButton("up", "Sposta su", () => moveBy(j.id, -1));
      up.disabled = i === 0;
      const down = miniButton("down", "Sposta giù", () => moveBy(j.id, 1));
      down.disabled = i === rest.length - 1;
      const hold = j.status === "queued" || j.status === "running"
        ? miniButton("pause", j.status === "queued" ? "Trattieni (non avviare)" : "Pausa", act("pause"))
        : miniButton("play", "Riprendi", act("resume"));
      const rm = miniButton("remove", "Annulla e togli dalla lista", act("remove"), "danger");
      li.append(k, t, st, up, down, hold, rm);
      return li;
    }));
  }
  fitWindow();
}

let fittedHeight = 0;
/// Sizes the window to the compact view (or back to normal).
async function fitWindow() {
  if (!tauri) return;
  const compact = document.body.classList.contains("compact");
  if (!compact) {
    if (fittedHeight) {
      fittedHeight = 0;
      await invoke("set_compact_window", { height: null }).catch(() => {});
    }
    return;
  }
  let h = Math.ceil($("#mini").scrollHeight);
  const banner = $("#update-banner");
  if (!banner.hidden) h += Math.ceil(banner.offsetHeight) + 8;
  if ($("#dlg-ask").open) h = Math.max(h, 440); // room for the conflict question
  if (Math.abs(h - fittedHeight) < 2) return;
  fittedHeight = h;
  await invoke("set_compact_window", { height: h }).catch(() => {});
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

  const jobPct = s === "done" ? 100 : pct(job.bytesDone, job.totalBytes);
  el.querySelector(".job-fill").style.width = `${jobPct.toFixed(1)}%`;
  const measured = job.totalBytes > 0 || s === "done";
  el.querySelector(".job-pct").textContent = measured ? fmtPct(jobPct) : "";
  // The file bar only means something while bytes are moving.
  const live = (s === "running" || s === "paused") && job.phase === "copying" && job.current;
  el.querySelector(".file-row").hidden = !live;
  const filePct = pct(job.currentBytes, job.currentSize);
  el.querySelector(".file-fill").style.width = `${filePct.toFixed(1)}%`;
  el.querySelector(".file-pct").textContent = live ? fmtPct(filePct) : "";
  el.querySelector(".file-row").title = live ? `${job.current}\n${fmtBytes(job.currentBytes)} di ${fmtBytes(job.currentSize)}` : "";

  const started = job.totalFiles > 0 || job.filesDone > 0;
  el.querySelector(".files").textContent = started ? `${job.filesDone} di ${job.totalFiles} file` + (job.filesSkipped ? ` (${job.filesSkipped} saltati)` : "") : "";
  el.querySelector(".bytes").textContent = job.totalBytes ? `${fmtBytes(job.bytesDone)} di ${fmtBytes(job.totalBytes)}` : "";
  el.querySelector(".speed").textContent = s === "running" && job.bytesPerSec > 0 ? `${fmtBytes(job.bytesPerSec)}/s` : "";
  el.querySelector(".eta").textContent = s === "running" && job.etaSecs != null ? `mancano ${fmtTime(job.etaSecs)}` : "";
  el.querySelector(".elapsed").textContent = job.elapsedSecs != null ? `${finished ? "durata" : "trascorso"} ${fmtTime(job.elapsedSecs)}` : "";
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
    fitWindow();
  }
}

// Esc must not leave the job waiting with no way back to the question.
$("#dlg-ask").addEventListener("cancel", (e) => e.preventDefault());
$("#dlg-ask").addEventListener("close", async () => {
  const dlg = $("#dlg-ask");
  const choice = dlg.returnValue;
  const id = askingId;
  askingId = null;
  fitWindow();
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

let extraDests = [];

function renderExtraDests() {
  const ul = $("#new-extra-dests");
  ul.hidden = extraDests.length === 0;
  ul.replaceChildren(...extraDests.map((d, i) => {
    const li = document.createElement("li");
    const span = document.createElement("span");
    span.textContent = d;
    const x = document.createElement("button");
    x.type = "button";
    x.className = "icon";
    x.textContent = "✕";
    x.title = "Togli questa destinazione";
    x.onclick = () => { extraDests.splice(i, 1); renderExtraDests(); };
    li.append(span, x);
    return li;
  }));
}

$("#new-add-dest").onclick = async () => {
  for (const d of await invoke("pick_folders")) if (!extraDests.includes(d)) extraDests.push(d);
  renderExtraDests();
};

async function openNewJob(sources = []) {
  newSources = [...sources];
  extraDests = [];
  renderExtraDests();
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
      dests: [$("#new-dest").value.trim(), ...extraDests],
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

let settingsCache = {};

async function setCompact(on, save = true) {
  document.body.classList.toggle("compact", on);
  if (on) renderMini();
  await fitWindow();
  if (save) {
    settingsCache.compact = on;
    saveSettings();
  }
}
$("#btn-compact").onclick = () => setCompact(true);
$("#mini-expand").onclick = () => setCompact(false);
$("#mini-new").onclick = () => { setCompact(false); openNewJob(); };
$("#mini-settings").onclick = async () => { await setCompact(false); $("#btn-settings").click(); };
$("#mini-pause-all").onclick = () => $("#btn-pause-all").click();
$("#mini-queue").addEventListener("toggle", fitWindow);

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
  $("#set-by-disk").checked = !!s.parallelByDisk;
  settingsCache = s;
  $("#set-autostart").checked = await invoke("get_autostart");
  $("#set-default").checked = await invoke("get_default_handler");
  $("#set-updates").checked = s.checkUpdates !== false;
  showUpdateStatus();
  $("#dlg-settings").showModal();
  showShellStatus();
};

async function saveSettings(e) {
  // Fields from the dialog only when it is the dialog that changed.
  if (e && e.target) {
    Object.assign(settingsCache, {
      defaultConflict: $("#set-conflict").value,
      maxParallel: Number($("#set-parallel").value),
      closeToTray: $("#set-tray").checked,
      parallelByDisk: $("#set-by-disk").checked,
      checkUpdates: $("#set-updates").checked,
    });
  }
  try {
    await invoke("set_settings", { settings: settingsCache });
  } catch (err) {
    toast(String(err));
  }
}
$("#set-conflict").onchange = saveSettings;
$("#set-parallel").onchange = saveSettings;
$("#set-tray").onchange = saveSettings;
$("#set-by-disk").onchange = saveSettings;
$("#set-updates").onchange = saveSettings;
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

// ------------------------------------------------------------ updates

let update = null; // last answer of check_update
let updateDismissed = false;

function showUpdateStatus(err) {
  const st = $("#upd-status");
  invoke("app_version").then((v) => ($("#upd-current").textContent = v));
  if (err) st.textContent = String(err);
  else if (update && update.available) st.textContent = `È disponibile la versione ${update.latest}.`;
  else if (update) st.textContent = "Zcopier è aggiornato.";
  $("#upd-install").hidden = !(update && update.available && update.installerUrl);
  $("#upd-install").textContent = update && update.available ? `Installa la ${update.latest}` : "Installa";
  const banner = $("#update-banner");
  banner.hidden = !(update && update.available && update.installerUrl) || updateDismissed;
  if (update) $("#upd-banner-ver").textContent = update.latest;
  if (document.body.classList.contains("compact")) fitWindow();
}

async function checkUpdate(manual) {
  if (manual) {
    $("#upd-check").disabled = true;
    $("#upd-status").textContent = "Controllo in corso…";
  }
  try {
    update = await invoke("check_update");
    if (manual) updateDismissed = false;
    showUpdateStatus();
  } catch (err) {
    if (manual) showUpdateStatus(err);
  } finally {
    $("#upd-check").disabled = false;
  }
}

async function installUpdate(force = false) {
  if (!update || !update.installerUrl) return;
  toast(`Scarico Zcopier ${update.latest}…`);
  try {
    await invoke("install_update", { url: update.installerUrl, name: update.installerName, force });
  } catch (err) {
    if (String(err) === "busy") $("#dlg-update-busy").showModal();
    else toast(`Aggiornamento non riuscito: ${err}`);
  }
}

$("#upd-check").onclick = () => checkUpdate(true);
$("#upd-install").onclick = () => installUpdate();
$("#upd-banner-install").onclick = () => installUpdate();
$("#upd-banner-notes").onclick = () => update && invoke("open_folder", { path: update.pageUrl });
$("#upd-banner-close").onclick = () => {
  updateDismissed = true;
  showUpdateStatus();
};
$("#dlg-update-busy").addEventListener("close", () => {
  if ($("#dlg-update-busy").returnValue === "install") installUpdate(true);
});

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
invoke("get_settings").then((s) => {
  settingsCache = s;
  if (s.compact) setCompact(true, false);
  if (s.checkUpdates !== false) setTimeout(() => checkUpdate(false), 8000);
});

// ------------------------------------------------------------ browser preview

function fakeInvoke(cmd) {
  if (cmd === "get_queue") {
    return Promise.resolve({
      version: 1, paused: false, maxParallel: 1, overall: 0.42, totalBytes: 7.3e9, bytesDone: 3.1e9, bytesPerSec: 412e6, etaSecs: 11, etaPartial: true, elapsedSecs: 83,
      jobs: [
        { id: 1, kind: "copy", sources: ["C:\\Foto\\Vacanze 2026", "C:\\Foto\\Natale"], dest: "E:\\Backup\\Foto", conflict: "rename", status: "running", phase: "copying", totalFiles: 1840, totalBytes: 7.2e9, filesDone: 790, bytesDone: 3.1e9, filesSkipped: 0, current: "C:\\Foto\\Vacanze 2026\\IMG_2231.CR3", currentBytes: 31e6, currentSize: 48e6, elapsedSecs: 83, bytesPerSec: 412e6, etaSecs: 10, failures: [], failureCount: 0 },
        { id: 2, kind: "move", sources: ["D:\\Download\\iso"], dest: "F:\\Archivio", conflict: "ask", status: "queued", phase: "waiting", totalFiles: 0, totalBytes: 0, filesDone: 0, bytesDone: 0, filesSkipped: 0, current: "", bytesPerSec: 0, etaSecs: null, failures: [], failureCount: 0 },
        { id: 3, kind: "copy", sources: ["C:\\Progetti"], dest: "\\\\nas\\condivisa", conflict: "rename", status: "failed", phase: "finished", totalFiles: 12, totalBytes: 4e6, filesDone: 12, bytesDone: 4e6, filesSkipped: 1, current: "", elapsedSecs: 4, bytesPerSec: 0, etaSecs: null, failures: [{ path: "C:\\Progetti\\db.lock", error: "Il file è in uso da un altro processo." }], failureCount: 1 },
      ],
    });
  }
  if (cmd === "get_default_handler") return Promise.resolve(false);
  if (cmd === "get_settings") return Promise.resolve({ defaultConflict: "ask", maxParallel: 1, closeToTray: true, parallelByDisk: false, compact: false, checkUpdates: true });
  if (cmd === "get_autostart") return Promise.resolve(false);
  if (cmd === "app_version") return Promise.resolve("0.1.0");
  if (cmd === "check_update") return Promise.resolve({ current: "0.1.0", latest: "0.2.0", available: true, notes: "", pageUrl: "", installerUrl: "https://x", installerName: "Zcopier_0.2.0_x64-setup.exe" });
  if (cmd === "shell_status") return Promise.resolve({ dllFound: true, installed: false, dllPath: "" });
  if (cmd.startsWith("pick_")) return Promise.resolve(cmd === "pick_folder" ? null : []);
  return Promise.resolve(true);
}
