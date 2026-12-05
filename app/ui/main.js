"use strict";

// Works inside Tauri; outside it (opening index.html in a browser) a small
// fake backend lets you look at the UI.
const tauri = window.__TAURI__;
const invoke = tauri ? tauri.core.invoke : fakeInvoke;
const listen = tauri ? tauri.event.listen : () => Promise.resolve();

const $ = (sel) => document.querySelector(sel);

const CONFLICTS = [
  ["ask", t("Ask me")],
  ["rename", t("Keep both")],
  ["skip", t("Skip")],
  ["overwrite-if-newer", t("Replace if newer")],
  ["overwrite", t("Replace")],
];

const STATUS_LABEL = {
  queued: t("Queued"),
  held: t("Held"),
  running: t("Running"),
  paused: t("Paused"),
  done: t("Done"),
  failed: t("With errors"),
  cancelled: t("Cancelled"),
};

// ------------------------------------------------------------ theme

// "auto" follows Windows' app mode; the choice is cached locally so the page
// starts in the right colors before the settings arrive from the backend.
const darkQuery = window.matchMedia("(prefers-color-scheme: dark)");
let themeSetting = (() => {
  try { return localStorage.getItem("zcopier-theme") || "auto"; } catch { return "auto"; }
})();
const urlTheme = new URLSearchParams(location.search).get("theme"); // browser preview
if (!tauri && urlTheme) themeSetting = urlTheme;

function applyTheme(setting) {
  themeSetting = setting || "auto";
  const dark = themeSetting === "dark" || (themeSetting === "auto" && darkQuery.matches);
  document.documentElement.dataset.theme = dark ? "dark" : "light";
  try { localStorage.setItem("zcopier-theme", themeSetting); } catch {}
  if (tauri && tauri.window) {
    // Title bar colors: null lets Windows decide.
    tauri.window.getCurrentWindow().setTheme(themeSetting === "auto" ? null : themeSetting).catch(() => {});
  }
}
darkQuery.addEventListener("change", () => applyTheme(themeSetting));
applyTheme(themeSetting);

let queue = { jobs: [], paused: false, overall: null };
let dragId = null;

// ------------------------------------------------------------ formatting

function fmtBytes(n) {
  if (!n) return "0 B";
  const u = ["B", "KB", "MB", "GB", "TB"];
  let i = 0;
  while (n >= 1024 && i < u.length - 1) { n /= 1024; i++; }
  return `${n.toFixed(n < 10 && i > 0 ? 1 : 0).replace(".", DECIMAL)} ${u[i]}`;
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
  // A name the user gave it in the queue, else a preset's.
  if (job.name) return job.name;
  if (job.defaultName) return job.defaultName;
  const first = baseName(job.sources[0] || "");
  const more = job.sources.length - 1;
  return more > 0 ? t("{first} and {n} more", { first, n: more }) : first;
}

// ------------------------------------------------------------ renaming a job

// The job being renamed: its text field and the element it stands in for.
let renaming = null;

/// Turns a job's name into a text field: Enter keeps the new name, Esc goes
/// back, an empty field puts back the default name. `hide` is the element
/// the field replaces.
function startRename(job, hide) {
  if (renaming) finishRename(renaming.id === job.id);
  const shown = jobTitle(job);
  const input = document.createElement("input");
  input.type = "text";
  input.className = "rename-input";
  input.value = shown;
  input.maxLength = 120;
  input.placeholder = jobTitle({ ...job, name: "" });
  input.setAttribute("aria-label", t("Job name"));
  input.title = t("Enter to keep, Esc to go back. Leave it empty for the default name.");
  hide.hidden = true;
  hide.after(input);
  renaming = { id: job.id, input, hide, shown };
  input.addEventListener("keydown", (e) => {
    if (e.key === "Enter") { e.preventDefault(); finishRename(true); }
    else if (e.key === "Escape") { e.preventDefault(); e.stopPropagation(); finishRename(false); }
  });
  input.addEventListener("blur", () => { if (renaming?.input === input) finishRename(true); });
  input.addEventListener("click", (e) => e.stopPropagation());
  input.addEventListener("dblclick", (e) => e.stopPropagation());
  input.focus();
  input.select();
}

function finishRename(save) {
  const r = renaming;
  if (!r) return;
  renaming = null;
  const name = r.input.value.trim();
  r.input.remove();
  r.hide.hidden = false;
  if (save && name !== r.shown) invoke("rename_job", { id: r.id, name }).then(refresh);
  else render();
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
  sampleSpeeds(queue.jobs.some((j) => UNFINISHED.includes(j.status)));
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
  const failed = queue.jobs.filter((j) => j.status === "failed").length;
  let summary = t("No transfers in the queue");
  if (pending.length) {
    const speed = active.reduce((a, j) => a + j.bytesPerSec, 0);
    summary = pending.length === 1 ? t("1 job to complete") : t("{n} jobs to complete", { n: pending.length });
    if (active.length) summary += ` · ${fmtBytes(speed)}/s`;
    if (queue.paused) summary += ` · ${t("queue paused")}`;
    if (failed) summary += ` · ${withErrors(failed)}`;
  } else if (queue.jobs.length) {
    summary = finishedSummary();
  }
  $("#summary").textContent = summary;
  $("#summary").classList.toggle("has-errors", failed > 0 && !pending.length);
  renderQueuePanel(pending.length > 0);
  if (document.body.classList.contains("compact")) renderMini();
  const pa = $("#btn-pause-all");
  setToolButton(pa, queue.paused ? "play" : "pause", queue.paused ? t("Resume queue") : t("Pause queue"));
  pa.disabled = !pending.length && !queue.paused;
  $("#btn-clear").disabled = !queue.jobs.some((j) => ["done", "failed", "cancelled"].includes(j.status));
}

/// "1 with errors" / "2 with errors".
function withErrors(n) {
  return n === 1 ? t("1 job with errors") : t("{n} jobs with errors", { n });
}

/// What the queue says once nothing is left to do. Failed jobs are named first,
/// so a file that wasn't copied never hides behind "finished".
function finishedSummary() {
  const count = (s) => queue.jobs.filter((j) => j.status === s).length;
  const done = count("done");
  const failed = count("failed");
  const cancelled = count("cancelled");
  if (!failed && !cancelled) return t("All jobs have finished");
  const parts = [];
  if (failed) parts.push(withErrors(failed));
  if (done) parts.push(done === 1 ? t("1 completed") : t("{n} completed", { n: done }));
  if (cancelled) parts.push(cancelled === 1 ? t("1 cancelled") : t("{n} cancelled", { n: cancelled }));
  return `${t("Finished:")} ${parts.join(" · ")}`;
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
  drawQueueBar($("#overall-fill"), !!q.paused);
  const failed = q.jobs.some((j) => j.status === "failed");
  $("#q-pct").textContent = busy ? fmtPct(p) : failed ? t("With errors") : t("Complete");
  $("#q-pct").classList.toggle("has-errors", !busy && failed);
  $("#q-bytes").textContent = busy && q.totalBytes ? t(q.etaPartial ? "{done} of {total} so far" : "{done} of {total}", { done: fmtBytes(q.bytesDone), total: fmtBytes(q.totalBytes) }) : "";
  $("#q-speed").textContent = busy && q.bytesPerSec > 0 ? `${fmtBytes(q.bytesPerSec)}/s` : "";
  $("#q-elapsed").textContent = q.elapsedSecs != null ? t(busy ? "elapsed {time}" : "took {time}", { time: fmtTime(q.elapsedSecs) }) : "";
  if (!busy && q.bytesDone > 0) $("#q-bytes").textContent = t("{size} transferred", { size: fmtBytes(q.bytesDone) });
  $("#q-eta").textContent = busy && q.etaSecs != null ? t(q.etaPartial ? "at least {time} left" : "{time} left", { time: fmtTime(q.etaSecs) }) : "";
}

// ------------------------------------------------------------ speed graph

// The speed is plotted against the bytes copied, so the graph lines up with the
// bar it sits in. Each history keeps at most GRAPH_BUCKETS buckets of a fixed
// byte width; when the bytes outgrow them, neighbors merge and the width doubles,
// so memory stays the same however long the copy is. It is all sampled here from
// the queue updates the UI already gets: the engine does no extra work.
const GRAPH_BUCKETS = 120;
const histories = new Map(); // job id, or "queue" -> history

function graphOn() {
  return settingsCache.speedGraph !== false;
}

/// The whole-queue bar: speed graph, or a plain thick bar (Settings).
function queueGraphOn() {
  return graphOn() && settingsCache.queueBar !== "bar";
}

/// Draws the whole-queue bar the way Settings asks.
function drawQueueBar(fill, paused) {
  const bar = fill.parentElement;
  bar.classList.toggle("thick", !queueGraphOn());
  drawGraph(bar, queueGraphOn() ? "queue" : null, queue.bytesDone, queue.totalBytes, paused);
}

function graphSample(key, done, total, speed) {
  let h = histories.get(key);
  if (!h || done < h.last) {
    h = { width: 0, sum: [], n: [], last: 0 };
    histories.set(key, h);
  }
  if (!(total > 0)) return;
  if (!h.width) h.width = Math.max(1, total / GRAPH_BUCKETS);
  while (done >= h.width * GRAPH_BUCKETS) {
    const sum = [], n = [];
    for (let i = 0; i < GRAPH_BUCKETS; i++) {
      sum[i >> 1] = (sum[i >> 1] || 0) + (h.sum[i] || 0);
      n[i >> 1] = (n[i >> 1] || 0) + (h.n[i] || 0);
    }
    h.sum = sum;
    h.n = n;
    h.width *= 2;
  }
  h.last = done;
  if (speed > 0) {
    const i = Math.floor(done / h.width);
    h.sum[i] = (h.sum[i] || 0) + speed;
    h.n[i] = (h.n[i] || 0) + 1;
  }
}

/// Records one sample per running job and for the whole queue.
function sampleSpeeds(busy) {
  const keep = new Set();
  if (graphOn()) {
    for (const j of queue.jobs) {
      if (j.status !== "running" && j.status !== "paused") continue;
      keep.add(j.id);
      if (j.status === "running" && j.phase === "copying") graphSample(j.id, j.bytesDone, j.totalBytes, j.bytesPerSec);
    }
    if (busy) {
      keep.add("queue");
      if (!queue.paused) graphSample("queue", queue.bytesDone, queue.totalBytes, queue.bytesPerSec);
    }
  }
  for (const k of histories.keys()) if (!keep.has(k)) histories.delete(k);
}

/// Turns a .progress bar into a graph (or back) and draws the history in it.
function drawGraph(bar, key, done, total, paused) {
  const h = graphOn() && key != null && total > 0 ? histories.get(key) : null;
  bar.classList.toggle("graph", !!h);
  let canvas = bar.querySelector("canvas");
  if (!h) {
    if (canvas) canvas.remove();
    return;
  }
  if (!canvas) {
    canvas = document.createElement("canvas");
    canvas.setAttribute("aria-hidden", "true");
    bar.append(canvas);
  }
  const dpr = window.devicePixelRatio || 1;
  const W = Math.round(bar.clientWidth * dpr), H = Math.round(bar.clientHeight * dpr);
  if (!W || !H) return;
  if (canvas.width !== W) canvas.width = W;
  if (canvas.height !== H) canvas.height = H;
  const g = canvas.getContext("2d");
  g.clearRect(0, 0, W, H);

  const pts = [];
  let max = 0;
  for (let i = 0; i < h.sum.length; i++) {
    if (!h.n[i]) continue;
    const v = h.sum[i] / h.n[i];
    max = Math.max(max, v);
    pts.push([Math.min(done, (i + 0.5) * h.width) / total * W, v]);
  }
  if (!pts.length) return;
  // Run the line from the start of the bar to where the fill ends.
  pts.unshift([0, pts[0][1]]);
  pts.push([Math.min(1, done / total) * W, pts[pts.length - 1][1]]);
  const top = 3 * dpr;
  const y = (v) => H - (v / (max * 1.12)) * (H - top);
  const color = getComputedStyle(bar).getPropertyValue(paused ? "--warn" : "--accent").trim();
  g.beginPath();
  g.moveTo(pts[0][0], H);
  for (const [x, v] of pts) g.lineTo(x, y(v));
  g.lineTo(pts[pts.length - 1][0], H);
  g.closePath();
  g.globalAlpha = 0.28;
  g.fillStyle = color;
  g.fill();
  g.globalAlpha = 1;
  g.beginPath();
  pts.forEach(([x, v], i) => (i ? g.lineTo(x, y(v)) : g.moveTo(x, y(v))));
  g.lineWidth = 1.5 * dpr;
  g.lineJoin = "round";
  g.strokeStyle = color;
  g.stroke();
}

// ------------------------------------------------------------ icons

const ICONS = {
  plus: '<path d="M8 3v10M3 8h10"/>',
  pause: '<path d="M5.5 3.5v9M10.5 3.5v9"/>',
  play: '<path d="M5 3.2v9.6L12.5 8z" fill="currentColor" stroke="none"/>',
  stop: '<rect x="4" y="4" width="8" height="8" rx="1.2"/>',
  edit: '<path d="M10.5 2.5l3 3-7.5 7.5H3v-3z"/>',
  eye: '<path d="M1.5 8s2.4-4.5 6.5-4.5S14.5 8 14.5 8s-2.4 4.5-6.5 4.5S1.5 8 1.5 8z"/><circle cx="8" cy="8" r="1.8"/>',
  eyeOff: '<path d="M1.5 8s2.4-4.5 6.5-4.5S14.5 8 14.5 8s-2.4 4.5-6.5 4.5S1.5 8 1.5 8z"/><path d="M2.5 13.5l11-11"/>',
  clear: '<path d="M2.5 4.5h11M6 4.5V3h4v1.5M4 4.5l.7 8.5h6.6l.7-8.5"/>',
  compact: '<rect x="2" y="3" width="12" height="10" rx="1.5"/><path d="M5 9.5h6"/>',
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

document.querySelectorAll(".ib[data-icon], .icon[data-icon]").forEach((b) => { b.innerHTML = icon(b.dataset.icon); });

/// Toolbar button: icon plus a label that hides when the window is narrow,
/// where the title and aria-label still name it.
function setToolButton(btn, name, label) {
  if (btn.dataset.icon !== name || !btn.querySelector("svg")) {
    btn.dataset.icon = name;
    btn.querySelector("svg")?.remove();
    btn.insertAdjacentHTML("afterbegin", icon(name));
  }
  if (label != null) {
    const l = btn.querySelector(".lbl");
    if (l) l.textContent = label;
    btn.setAttribute("aria-label", label);
  }
}
document.querySelectorAll(".tb[data-icon]").forEach((b) => {
  b.insertAdjacentHTML("afterbegin", icon(b.dataset.icon));
  b.setAttribute("aria-label", b.querySelector(".lbl")?.textContent.trim() || b.title);
});

// ------------------------------------------------------------ compact view

const UNFINISHED = ["running", "paused", "queued", "held"];

function miniButton(name, title, onclick, cls = "") {
  const b = document.createElement("button");
  b.className = `ib ${cls}`;
  setIcon(b, name, title);
  b.onclick = onclick;
  return b;
}

// Which parts of the compact queue are open. The whole list starts open; a job
// shows its files when opened, and the job being copied starts opened.
const miniOpen = {
  list: (() => { try { return localStorage.getItem("zcopier-mini-queue") !== "closed"; } catch { return true; } })(),
  jobs: new Map(), // job id -> true / false, set by the user
};

function kindLabel(j) {
  return j.kind === "move" ? t("Move") : t("Copy");
}

function renderMini() {
  const q = queue;
  const pending = q.jobs.filter((j) => UNFINISHED.includes(j.status));
  const current = q.jobs.find((j) => j.status === "running") || q.jobs.find((j) => j.status === "paused");
  const running = q.jobs.filter((j) => j.status === "running").length;

  const failedJobs = q.jobs.filter((j) => j.status === "failed");
  $("#mini-sum").textContent = pending.length
    ? `${pending.length === 1 ? t("1 job to complete") : t("{n} jobs to complete", { n: pending.length })}${running > 1 ? ` · ${t("{n} in parallel", { n: running })}` : ""}${q.bytesPerSec > 0 ? ` · ${fmtBytes(q.bytesPerSec)}/s` : ""}`
    : q.jobs.length ? finishedSummary() : t("Queue empty");
  $("#mini-sum").classList.toggle("has-errors", failedJobs.length > 0 && !pending.length);
  setIcon($("#mini-pause-all"), q.paused ? "play" : "pause", q.paused ? t("Resume queue") : t("Pause queue"));

  // Top bar: the whole queue.
  const busy = pending.length > 0;
  const total = busy ? (q.overall || 0) * 100 : q.elapsedSecs != null ? 100 : 0;
  $("#mini-now").classList.toggle("paused", !!q.paused || current?.status === "paused");
  $("#mini-total-fill").style.width = `${total.toFixed(1)}%`;
  drawQueueBar($("#mini-total-fill"), !!q.paused);
  $("#mini-total-pct").textContent = busy ? fmtPct(total) : q.elapsedSecs != null ? (failedJobs.length ? t("With errors") : t("Complete")) : "";
  $("#mini-total-pct").classList.toggle("has-errors", !busy && failedJobs.length > 0);
  const tm = [];
  if (busy && q.totalBytes) tm.push(t(q.etaPartial ? "{done} of {total} so far" : "{done} of {total}", { done: fmtBytes(q.bytesDone), total: fmtBytes(q.totalBytes) }));
  if (busy && q.bytesPerSec > 0) tm.push(`${fmtBytes(q.bytesPerSec)}/s`);
  if (q.elapsedSecs != null) tm.push(t(busy ? "elapsed {time}" : "took {time}", { time: fmtTime(q.elapsedSecs) }));
  $("#mini-total-meta").textContent = tm.join(" · ") || t("Drop files or folders here, or use +");

  // The job in progress: its name on top, its current file on the bottom bar.
  $("#mini-job").hidden = !current;
  $("#mini-file").hidden = !current;
  $("#mini-file-meta").hidden = !current;
  if (current) {
    const j = current;
    const k = $("#mini-job-kind");
    k.textContent = kindLabel(j);
    k.classList.toggle("move", j.kind === "move");
    $("#mini-job-title").textContent = jobTitle(j);
    $("#mini-job-title").title = `${j.sources.join("\n")}\n→ ${j.dest}`;
    $("#mini-job-lead").textContent = j.question ? t("Waiting for an answer") : j.status === "running" && j.phase === "copying" && j.etaSecs != null ? t("{time} left", { time: fmtTime(j.etaSecs) }) : "";
    const scanning = j.phase === "scanning";
    const copying = j.phase === "copying" && !!j.current;
    const fp = copying ? pct(j.currentBytes, j.currentSize) : 0;
    $("#mini-file-fill").style.width = `${fp.toFixed(1)}%`;
    $("#mini-file-pct").textContent = copying ? fmtPct(fp) : "";
    $("#mini-file").classList.toggle("scanning", scanning);
    const fm = [];
    if (scanning) fm.push(t("Scanning…"));
    else if (j.phase === "cleaning") fm.push(t("Cleaning up source…"));
    else if (copying) fm.push(`${baseName(j.current)} · ${t("{done} of {total}", { done: fmtBytes(j.currentBytes), total: fmtBytes(j.currentSize) })}`);
    if (j.totalFiles) fm.push(t("{done} of {total} files", { done: j.filesDone.toLocaleString(LOCALE), total: j.totalFiles.toLocaleString(LOCALE) }));
    fm.push(`→ ${j.dest}`);
    $("#mini-file-meta").textContent = fm.join(" · ");
    $("#mini-file-meta").title = j.current || "";
    const pb = $("#mini-job-pause");
    setIcon(pb, j.status === "paused" ? "play" : "pause", j.status === "paused" ? t("Resume") : t("Pause"));
    pb.onclick = () => invoke("job_action", { id: j.id, action: j.status === "paused" ? "resume" : "pause" }).then(refresh);
    $("#mini-job-cancel").onclick = () => confirmCancel(j, "cancel");
    $("#mini-job-title").ondblclick = () => startRename(j, $("#mini-job-title"));
  }

  // The queue: every unfinished job (the current one first), then the failed
  // ones (in red, with Retry) until they are cleared. Each job opens on its files.
  const shown = [...(current ? [current] : []), ...pending.filter((j) => j !== current), ...failedJobs];
  const doneCount = q.jobs.length - pending.length - failedJobs.length;
  const section = $("#mini-queue");
  section.hidden = shown.length === 0 && doneCount === 0;
  const waitingFiles = pending.reduce((a, j) => a + (j.filesWaiting || 0), 0);
  const qs = [];
  if (pending.length) qs.push(pending.length === 1 ? t("1 job") : t("{n} jobs", { n: pending.length }));
  if (waitingFiles) qs.push(waitingFiles === 1 ? t("1 file waiting") : t("{n} files waiting", { n: waitingFiles.toLocaleString(LOCALE) }));
  if (doneCount) qs.push(t("{n} finished", { n: doneCount }));
  const sum = $("#mini-queue-sum");
  sum.textContent = qs.join(" · ");
  if (failedJobs.length) {
    // Only the errors in red, so the rest stays readable.
    const err = document.createElement("span");
    err.className = "has-errors";
    err.textContent = withErrors(failedJobs.length);
    sum.append(qs.length ? " · " : "", err);
  }
  // Open the list the first time a job fails, so the error is in sight.
  if (failedJobs.length > (renderMini.failedSeen || 0)) miniOpen.list = true;
  renderMini.failedSeen = failedJobs.length;
  $("#mini-queue-head").setAttribute("aria-expanded", String(miniOpen.list));
  const list = $("#mini-list");
  list.hidden = !miniOpen.list || shown.length === 0;

  const isOpen = (j) => miniOpen.jobs.has(j.id) ? miniOpen.jobs.get(j.id) : j === current;
  const key = JSON.stringify(shown.map((j) => [j.id, jobTitle(j), j.status, j.question ? 1 : 0, isOpen(j), j.filesWaiting, (j.pendingFiles || []).slice(0, MINI_FILES).map((f) => f.index).join(), isOpen(j) ? j.current : "", j.failureCount]));
  // Not while a name is being typed in the list.
  if (list.dataset.key !== key && !(renaming && list.contains(renaming.input))) {
    list.dataset.key = key;
    const waiting = shown.filter((j) => j.status !== "failed" && j !== current);
    list.replaceChildren(...shown.map((j) => miniJobItem(j, j === current, isOpen(j), waiting.indexOf(j), waiting.length)));
  }
  // Only the percentage of the file being copied changes between rebuilds.
  if (current) {
    const live = list.querySelector(`li[data-id="${current.id}"] .mf-now .mf-size`);
    if (live) live.textContent = current.phase === "copying" ? t("copying {pct}", { pct: fmtPct(pct(current.currentBytes, current.currentSize)) }) : "";
  }
  fitWindow();
}

/// Up and down buttons that move a waiting file in its job's order.
function fileArrows(job, f, n, count) {
  const move = (delta) => () => invoke("move_file", { id: job.id, file: f.index, delta }).then(refresh);
  const up = miniButton("up", t("Copy sooner"), move(-1), "mf-btn");
  up.disabled = n === 0;
  const down = miniButton("down", t("Copy later"), move(1), "mf-btn");
  down.disabled = n === count - 1;
  return [up, down];
}

/// How many waiting files a job shows in the compact list.
const MINI_FILES = 30;

function miniJobItem(j, isCurrent, open, index, count) {
  const li = document.createElement("li");
  li.dataset.id = j.id;
  if (j.status === "failed") li.className = "failed";
  const row = document.createElement("div");
  row.className = "mq-job";
  const toggle = document.createElement("button");
  toggle.type = "button";
  toggle.className = "mq-toggle";
  toggle.setAttribute("aria-expanded", String(open));
  toggle.onclick = (e) => {
    // A double-click on the name renames the job: undo what the first click
    // did (open or close it), then edit the name in the rebuilt row.
    if (e.detail >= 2 && e.target.closest(".t")) {
      miniOpen.jobs.set(j.id, !open);
      renderMini();
      const again = $("#mini-list").querySelector(`li[data-id="${j.id}"] .mq-toggle`);
      if (again) startRename(j, again);
      return;
    }
    miniOpen.jobs.set(j.id, !open);
    renderMini();
  };
  const chev = document.createElement("span");
  chev.className = "chev";
  chev.setAttribute("aria-hidden", "true");
  const k = document.createElement("span");
  k.className = j.kind === "move" ? "k move" : "k";
  k.textContent = kindLabel(j);
  const tx = document.createElement("span");
  tx.className = "t";
  tx.textContent = `${jobTitle(j)} → ${j.dest}`;
  tx.title = `${j.sources.join("\n")}\n→ ${j.dest}`;
  const st = document.createElement("span");
  st.className = "st";
  if (j.question) st.textContent = t("Question");
  else if (j.status === "failed") st.textContent = j.failureCount === 1 ? t("1 item not transferred") : t("{n} items not transferred", { n: j.failureCount });
  else if (j.filesWaiting) st.textContent = j.filesWaiting === 1 ? t("1 file waiting") : t("{n} files waiting", { n: j.filesWaiting.toLocaleString(LOCALE) });
  else if (j.status === "running" && j.phase === "scanning") st.textContent = t("Scanning…");
  else st.textContent = `${STATUS_LABEL[j.status]} · ${j.sources.length === 1 ? t("1 item") : t("{n} items", { n: j.sources.length })}`;
  toggle.append(chev, k, tx, st);
  row.append(toggle);
  row.append(miniButton("edit", t("Rename"), () => startRename(j, toggle), "b-rename"));

  const act = (a) => () => invoke("job_action", { id: j.id, action: a }).then(refresh);
  if (j.status === "failed") {
    row.append(miniButton("retry", t("Queue again"), act("retry")), miniButton("remove", t("Remove from the list"), act("remove")));
  } else if (!isCurrent) {
    const up = miniButton("up", t("Move up"), () => moveBy(j.id, -1));
    up.disabled = index <= 0;
    const down = miniButton("down", t("Move down"), () => moveBy(j.id, 1));
    down.disabled = index === count - 1;
    const hold = j.status === "queued" || j.status === "running"
      ? miniButton("pause", j.status === "queued" ? t("Hold (don't start)") : t("Pause"), act("pause"))
      : miniButton("play", t("Resume"), act("resume"));
    const rm = miniButton("remove", t("Cancel and remove from the list"), () => confirmCancel(j, "remove"), "danger");
    row.append(up, down, hold, rm);
  }
  li.append(row);
  if (!open) return li;

  const files = document.createElement("ul");
  files.className = "mq-files";
  const fileLine = (name, title, size, cls = "", arrows = null) => {
    const f = document.createElement("li");
    if (cls) f.className = cls;
    const n = document.createElement("span");
    n.className = "mf-name";
    n.textContent = name;
    if (title) n.title = title;
    const sz = document.createElement("span");
    sz.className = "mf-size";
    sz.textContent = size;
    f.append(n, sz);
    if (arrows) f.append(...arrows);
    return f;
  };
  const shownFiles = (j.pendingFiles || []).slice(0, MINI_FILES);
  if (j.status === "failed") {
    for (const f of j.failures.slice(0, MINI_FILES)) files.append(fileLine(baseName(f.path), `${f.path}: ${f.error}`, "", "mf-err"));
  } else if (j.filesWaiting || ((j.status === "running" || j.status === "paused") && j.current)) {
    if (j.current && j.phase === "copying") files.append(fileLine(baseName(j.current), j.current, "", "mf-now"));
    shownFiles.forEach((f, n) => files.append(fileLine(baseName(f.path), f.path, fmtBytes(f.size), "", fileArrows(j, f, n, j.filesWaiting))));
    const more = (j.filesWaiting || 0) - Math.min(MINI_FILES, (j.pendingFiles || []).length);
    if (more > 0) files.append(fileLine(more === 1 ? t("… and 1 more file") : t("… and {n} more files", { n: more.toLocaleString(LOCALE) }), "", "", "mf-more"));
  } else {
    // Not started: the files inside the folders are known only after the scan.
    for (const s of j.sources.slice(0, MINI_FILES)) files.append(fileLine(baseName(s), s, ""));
    files.append(fileLine(t("The files inside folders show up when the job starts."), "", "", "mf-more"));
  }
  li.append(files);
  return li;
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
  // Measure after layout, so a list that just opened counts.
  await new Promise((r) => requestAnimationFrame(r));
  if (!document.body.classList.contains("compact")) return;
  let h = Math.ceil($("#mini").getBoundingClientRect().height);
  const banner = $("#update-banner");
  if (!banner.hidden) h += Math.ceil(banner.offsetHeight) + 8;
  if ($("#dlg-ask").open) h = Math.max(h, 440); // room for the conflict question
  if ($("#dlg-cancel").open) h = Math.max(h, 300);
  if (Math.abs(h - fittedHeight) < 2) return;
  fittedHeight = h;
  // On failure, forget the height so the next render tries again.
  await invoke("set_compact_window", { height: h }).catch(() => { fittedHeight = -1; });
}

function createRow(id) {
  const el = $("#tpl-job").content.firstElementChild.cloneNode(true);
  el.dataset.id = id;
  el.querySelectorAll("[data-icon]").forEach((b) => { b.innerHTML = icon(b.dataset.icon); });
  const act = (a) => () => invoke("job_action", { id, action: a }).then(refresh);
  el.querySelector(".b-pause").onclick = act("pause");
  el.querySelector(".b-resume").onclick = act("resume");
  const job = () => queue.jobs.find((j) => j.id === id);
  el.querySelector(".b-cancel").onclick = () => confirmCancel(job(), "cancel");
  el.querySelector(".b-remove").onclick = () => confirmCancel(job(), "remove");
  el.querySelector(".b-retry").onclick = act("retry");
  el.querySelector(".b-open").onclick = () => invoke("open_folder", { path: el.querySelector(".dest").textContent });
  el.querySelector(".b-rename").onclick = () => startRename(job(), el.querySelector(".title"));
  el.querySelector(".title").ondblclick = () => startRename(job(), el.querySelector(".title"));
  el.querySelector(".b-up").onclick = () => moveBy(id, -1);
  el.querySelector(".b-down").onclick = () => moveBy(id, +1);
  el.querySelector(".dest").onclick = (e) => {
    e.preventDefault();
    invoke("open_folder", { path: e.currentTarget.textContent });
  };
  el.querySelector(".pending").addEventListener("toggle", (e) => {
    if (e.target.open) { delete e.target.dataset.key; render(); }
  });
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
  el.querySelector(".kind").textContent = job.kind === "move" ? t("Move") : t("Copy");
  el.querySelector(".kind").classList.toggle("move", job.kind === "move");
  const title = el.querySelector(".title");
  title.textContent = jobTitle(job);
  title.title = `${job.sources.join("\n")}\n\n${t("Double-click to rename")}`;
  const chip = el.querySelector(".chip");
  chip.className = `chip ${s}`;
  if (job.question) chip.className = "chip asking";
  chip.textContent = job.question ? t("Waiting for an answer") : s === "running" && job.phase === "scanning" ? t("Scanning…") : s === "running" && job.phase === "cleaning" ? t("Cleaning up source…") : STATUS_LABEL[s];
  el.querySelector(".dest").textContent = job.dest;

  const jobPct = s === "done" ? 100 : pct(job.bytesDone, job.totalBytes);
  el.querySelector(".job-fill").style.width = `${jobPct.toFixed(1)}%`;
  drawGraph(el.querySelector(".job-fill").parentElement, job.id, job.bytesDone, job.totalBytes, s === "paused");
  const measured = job.totalBytes > 0 || s === "done";
  el.querySelector(".job-pct").textContent = measured ? fmtPct(jobPct) : "";
  // The file bar only means something while bytes are moving.
  const live = (s === "running" || s === "paused") && job.phase === "copying" && job.current;
  el.querySelector(".file-row").hidden = !live;
  const filePct = pct(job.currentBytes, job.currentSize);
  el.querySelector(".file-fill").style.width = `${filePct.toFixed(1)}%`;
  el.querySelector(".file-pct").textContent = live ? fmtPct(filePct) : "";
  el.querySelector(".file-row").title = live ? `${job.current}\n${t("{done} of {total}", { done: fmtBytes(job.currentBytes), total: fmtBytes(job.currentSize) })}` : "";

  const started = job.totalFiles > 0 || job.filesDone > 0;
  el.querySelector(".files").textContent = started ? t("{done} of {total} files", { done: job.filesDone, total: job.totalFiles }) + (job.filesSkipped ? ` (${t("{n} skipped", { n: job.filesSkipped })})` : "") : "";
  el.querySelector(".bytes").textContent = job.totalBytes ? t("{done} of {total}", { done: fmtBytes(job.bytesDone), total: fmtBytes(job.totalBytes) }) : "";
  el.querySelector(".speed").textContent = s === "running" && job.bytesPerSec > 0 ? `${fmtBytes(job.bytesPerSec)}/s` : "";
  // What the user watches for: time left, on the title line.
  el.querySelector(".lead").textContent = s === "running" && job.phase === "copying" && job.etaSecs != null ? t("{time} left", { time: fmtTime(job.etaSecs) }) : "";
  // A finished job sums up what it did instead of "x of y".
  if (finished && s !== "cancelled" && job.filesDone) {
    el.querySelector(".files").textContent = (job.filesDone === 1 ? t("1 file") : t("{n} files", { n: job.filesDone.toLocaleString(LOCALE) })) + (job.filesSkipped ? ` (${t("{n} skipped", { n: job.filesSkipped })})` : "");
    el.querySelector(".bytes").textContent = fmtBytes(job.bytesDone);
  }
  // Some files missing is not the whole job failing: the bar keeps the done color.
  el.classList.toggle("partial", s === "failed" && job.filesDone > 0);
  el.querySelector(".elapsed").textContent = job.elapsedSecs != null ? t(finished ? "took {time}" : "elapsed {time}", { time: fmtTime(job.elapsedSecs) }) : "";
  el.querySelector(".current").textContent = job.status === "running" || job.status === "paused" ? job.current : "";

  // The files still waiting in this job (the next ones), or, before it starts,
  // the items picked: the files inside folders are known only after the scan.
  const pend = el.querySelector(".pending");
  const files = job.pendingFiles || [];
  const notStarted = (s === "queued" || s === "held") && job.sources.length > 1;
  pend.hidden = !(job.filesWaiting > 0 && (s === "running" || s === "paused")) && !notStarted;
  if (!pend.hidden) {
    pend.classList.toggle("items", notStarted);
    pend.querySelector("summary").textContent = notStarted
      ? t("{n} items picked", { n: job.sources.length })
      : job.filesWaiting === 1 ? t("1 file waiting") : t("{n} files waiting", { n: job.filesWaiting.toLocaleString(LOCALE) });
    const key = notStarted ? `s${job.sources.length}` : `${job.filesWaiting}|${files.map((f) => f.index).join()}`;
    if (pend.dataset.key !== key && (pend.open || pend.dataset.key == null)) {
      pend.dataset.key = key;
      const rowsOf = notStarted
        ? job.sources.map((p) => [baseName(p), dirName(p), "", null])
        : files.map((f) => [baseName(f.path), dirName(f.path), fmtBytes(f.size), f]);
      pend.querySelector("ol").replaceChildren(...rowsOf.map(([name, dir, size, f], n) => {
        const li = document.createElement("li");
        for (const [cls, text] of [["pf-name", name], ["pf-dir", dir], ["pf-size", size]]) {
          const sp = document.createElement("span");
          sp.className = cls;
          sp.textContent = text;
          sp.title = text;
          li.append(sp);
        }
        const btns = document.createElement("span");
        btns.className = "pf-btns";
        if (f) btns.append(...fileArrows(job, f, n, job.filesWaiting));
        li.append(btns);
        return li;
      }));
      const more = notStarted ? 0 : job.filesWaiting - files.length;
      const p = pend.querySelector(".pending-more");
      p.textContent = notStarted
        ? t("The files inside folders show up when the job starts.")
        : more > 0 ? t("… and {n} more files (the list shows the next {shown})", { n: more.toLocaleString(LOCALE), shown: files.length }) : "";
      p.hidden = !p.textContent;
    }
  }

  const fails = el.querySelector(".failures");
  fails.hidden = job.failureCount === 0;
  if (job.failureCount) {
    fails.querySelector("summary").textContent = job.failureCount === 1 ? t("1 item not transferred") : t("{n} items not transferred", { n: job.failureCount });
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
  el.querySelector(".b-pause").textContent = s === "queued" ? t("Hold") : t("Pause");
  el.querySelector(".b-pause").title = s === "queued" ? t("Don't start until resumed") : t("Pause");
  show(".b-resume", s === "paused" || s === "held");
  show(".b-retry", s === "failed" || s === "cancelled");
  show(".b-open", s === "done" || (s === "failed" && job.filesDone > 0));
  show(".b-cancel", !finished);
  show(".b-up", !finished);
  show(".b-down", !finished);
  el.querySelector(".b-up").disabled = index === 0;
  el.querySelector(".b-down").disabled = index === queue.jobs.length - 1;
  setIcon(el.querySelector(".b-remove"), "remove", finished ? t("Remove from the list") : t("Cancel and remove from the list"));
}

async function refresh() {
  queue = await invoke("get_queue");
  if (dragId == null) render();
  showQuestion();
}

// ------------------------------------------------------------ conflict question

let askingId = null;

function fmtDate(secs) {
  return secs == null ? "—" : new Date(secs * 1000).toLocaleString(LOCALE, { dateStyle: "short", timeStyle: "medium" });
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
  dlg.querySelector(".ask-job").textContent = `${job.kind === "move" ? t("Move") : t("Copy")}: ${jobTitle(job)} → ${job.dest}`;
  dlg.querySelector(".ask-name").textContent = baseName(q.dest);
  dlg.querySelector(".ask-dir").textContent = dirName(q.dest);
  const newer = q.srcModified != null && q.destModified != null ? (q.srcModified > q.destModified ? ` (${t("newer")})` : q.srcModified < q.destModified ? ` (${t("older")})` : "") : "";
  // Rounded sizes that look the same are shown to the byte.
  const roundedSame = fmtBytes(q.srcSize) === fmtBytes(q.destSize);
  const exact = (n) => t("{n} bytes", { n: n.toLocaleString(LOCALE) });
  dlg.querySelector(".ask-src-size").textContent = roundedSame && q.srcSize !== q.destSize ? exact(q.srcSize) : fmtBytes(q.srcSize);
  dlg.querySelector(".ask-dest-size").textContent = roundedSame && q.srcSize !== q.destSize ? exact(q.destSize) : fmtBytes(q.destSize);
  const same = dlg.querySelector(".ask-same");
  same.hidden = !(q.srcSize === q.destSize && q.srcModified != null && q.srcModified === q.destModified);
  same.textContent = t("Same size and same date: probably the same file.");
  dlg.querySelector(".ask-move").hidden = job.kind !== "move";
  dlg.querySelector(".ask-src-date").textContent = fmtDate(q.srcModified) + newer;
  dlg.querySelector(".ask-dest-date").textContent = fmtDate(q.destModified);
  if (!dlg.open) {
    $("#ask-all").checked = false;
    dlg.showModal();
    // Start on the choice that loses nothing, so Enter never cancels or overwrites.
    $("#ask-default").focus();
    fitWindow();
  }
}

// Enter on the checkbox would submit with the first button: keep it a checkbox.
$("#form-ask").addEventListener("keydown", (e) => {
  if (e.key === "Enter" && e.target.tagName !== "BUTTON") e.preventDefault();
});
$("#ask-cancel-job").onclick = () => {
  const job = queue.jobs.find((j) => j.id === askingId);
  if (job) confirmCancel(job, "cancel");
};

// ------------------------------------------------------------ cancel confirmation

let cancelling = null;

/// Asks before stopping a job that has already started; queued jobs have
/// nothing to lose (and Retry brings a cancelled one back), so they go at once.
function confirmCancel(job, action) {
  if (!job) return;
  const run = () => invoke("job_action", { id: job.id, action }).then(refresh);
  if (!["running", "paused"].includes(job.status)) return run();
  cancelling = { id: job.id, action };
  const dlg = $("#dlg-cancel");
  const remove = action === "remove";
  $("#cancel-title").textContent = remove ? t("Cancel and remove this job?") : t("Cancel this job?");
  dlg.querySelector(".cancel-job").textContent = `${job.kind === "move" ? t("Move") : t("Copy")}: ${jobTitle(job)} → ${job.dest}`;
  let body;
  if (job.phase === "cleaning") body = t("The copy is complete and the originals are being deleted from the source. Cancelling now doesn't bring them back.");
  else if (job.kind === "move") body = t("Nothing is deleted from the source: the originals are only deleted when the whole job has finished. Files already copied stay in {dest}.", { dest: job.dest });
  else body = t("Files already copied stay in {dest}. The rest isn't copied.", { dest: job.dest });
  $("#cancel-body").textContent = body;
  $("#cancel-confirm").textContent = remove ? t("Cancel and remove") : t("Cancel the job");
  dlg.showModal();
  $("#cancel-keep").focus();
  fitWindow();
}

$("#dlg-cancel").addEventListener("close", () => {
  const c = cancelling;
  cancelling = null;
  fitWindow();
  if (c && $("#dlg-cancel").returnValue === "confirm") invoke("job_action", { id: c.id, action: c.action }).then(refresh);
});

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
    await invoke("answer_conflict", { id, choice, applyToAll: $("#ask-all").checked });
  } catch (err) {
    toast(String(err));
  }
  refresh();
});

// ------------------------------------------------------------ toast

let toastTimer;
function toast(msg) {
  const el = $("#toast");
  el.textContent = msg;
  el.hidden = false;
  clearTimeout(toastTimer);
  toastTimer = setTimeout(() => (el.hidden = true), 5000);
}

// ------------------------------------------------------------ new job dialog

let newSources = [];

function renderSources() {
  const ul = $("#new-sources");
  if (!newSources.length) {
    const li = document.createElement("li");
    li.className = "placeholder";
    li.textContent = t("Nothing yet. Add files or folders, or drop them on the window.");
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
    del.className = "ib";
    setIcon(del, "remove", t("Remove"));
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
    x.className = "ib";
    setIcon(x, "remove", t("Remove this destination"));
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
  syncMoveNote();
  renderSources();
  const dlg = $("#dlg-new");
  if (!dlg.open) dlg.showModal();
}

function addSources(paths) {
  for (const p of paths) if (!newSources.includes(p)) newSources.push(p);
  renderSources();
}

function syncMoveNote() {
  $("#new-move-note").hidden = document.querySelector('input[name="kind"]:checked').value !== "move";
}
document.querySelectorAll('input[name="kind"]').forEach((r) => r.addEventListener("change", syncMoveNote));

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
$("#mini-queue-head").onclick = () => {
  miniOpen.list = !miniOpen.list;
  try { localStorage.setItem("zcopier-mini-queue", miniOpen.list ? "open" : "closed"); } catch {}
  renderMini();
};

$("#btn-pause-all").onclick = () => invoke("queue_action", { action: queue.paused ? "resume-all" : "pause-all" }).then(refresh);
$("#btn-clear").onclick = () => invoke("queue_action", { action: "clear-finished" }).then(refresh);

async function showShellStatus(st) {
  st = st || (await invoke("shell_status"));
  const p = $("#shell-status");
  if (!st.dllFound) {
    p.textContent = t("zcopier_shell.dll is not in the program folder, so the context menu is not available.");
  } else if (st.installed) {
    p.textContent = t("On: Zcopier is in the right-click menu and in right-button drag and drop. On Windows 11 it is under “Show more options”.");
  } else {
    p.textContent = t("Off. Turning it on adds Zcopier to the File Explorer right-click menu (for your user only, no admin rights needed).");
  }
  $("#shell-install").disabled = !st.dllFound || st.installed;
  $("#shell-remove").disabled = !st.dllFound || !st.installed;
}

$("#btn-settings").onclick = () => openSettings();

async function openSettings() {
  const s = await invoke("get_settings");
  fillConflictSelect($("#set-conflict"), s.defaultConflict);
  $("#set-parallel").value = String(s.maxParallel);
  $("#set-tray").checked = s.closeToTray;
  $("#set-by-disk").checked = !!s.parallelByDisk;
  $("#set-start-compact").checked = !!s.startCompact;
  settingsCache = s;
  $("#set-autostart").checked = await invoke("get_autostart");
  $("#set-default").checked = await invoke("get_default_handler");
  $("#set-updates").checked = s.checkUpdates !== false;
  $("#set-language").value = s.language || "auto";
  $("#set-theme").value = s.theme || "auto";
  $("#set-graph").checked = s.speedGraph !== false;
  $("#set-queue-bar").value = s.queueBar === "bar" ? "bar" : "graph";
  $("#set-start").value = s.onStart || "notify";
  $("#set-finish").value = s.onFinish || "notify";
  $("#set-finish-errors").value = s.onFinishErrors === "notify" ? "notify" : "open";
  showUpdateStatus();
  presetDraft = null;
  presetEditing = -1;
  presetMissing = [];
  renderPresets();
  $("#dlg-settings").showModal();
  showShellStatus();
  checkPresetFolders();
}

async function saveSettings(e) {
  // Fields from the dialog only when it is the dialog that changed.
  if (e && e.target) {
    Object.assign(settingsCache, {
      defaultConflict: $("#set-conflict").value,
      maxParallel: Number($("#set-parallel").value),
      closeToTray: $("#set-tray").checked,
      parallelByDisk: $("#set-by-disk").checked,
      startCompact: $("#set-start-compact").checked,
      checkUpdates: $("#set-updates").checked,
      language: $("#set-language").value,
      theme: $("#set-theme").value,
      speedGraph: $("#set-graph").checked,
      queueBar: $("#set-queue-bar").value,
      onStart: $("#set-start").value,
      onFinish: $("#set-finish").value,
      onFinishErrors: $("#set-finish-errors").value,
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
$("#set-start-compact").onchange = saveSettings;
$("#set-updates").onchange = saveSettings;
$("#set-finish").onchange = saveSettings;
$("#set-finish-errors").onchange = saveSettings;
$("#set-queue-bar").onchange = $("#set-graph").onchange = (e) => {
  saveSettings(e);
  render();
};
$("#set-theme").onchange = (e) => {
  applyTheme(e.target.value);
  saveSettings(e);
};
$("#set-language").onchange = async (e) => {
  await saveSettings(e);
  location.reload(); // texts are translated once, when the page loads
};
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
    if (box.checked && !(await invoke("shell_status")).installed) toast(t("Turn on the File Explorer integration too, otherwise Windows doesn't call Zcopier."));
  } catch (err) {
    box.checked = !box.checked;
    toast(String(err));
  }
};

for (const [btn, install] of [["#shell-install", true], ["#shell-remove", false]]) {
  $(btn).onclick = async () => {
    try {
      showShellStatus(await invoke("shell_install", { install }));
      toast(install ? t("Integration turned on. If you don't see the entries, reopen File Explorer.") : t("Integration turned off."));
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
  else if (update && update.available) st.textContent = t("Version {v} is available.", { v: update.latest });
  else if (update) st.textContent = t("Zcopier is up to date.");
  $("#upd-install").hidden = !(update && update.available && update.installerUrl);
  $("#upd-install").textContent = update && update.available ? t("Install {v}", { v: update.latest }) : t("Install");
  const banner = $("#update-banner");
  banner.hidden = !(update && update.available && update.installerUrl) || updateDismissed;
  if (update) $("#upd-banner-ver").textContent = update.latest;
  if (document.body.classList.contains("compact")) fitWindow();
}

async function checkUpdate(manual) {
  if (manual) {
    $("#upd-check").disabled = true;
    $("#upd-status").textContent = t("Checking…");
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
  toast(t("Downloading Zcopier {v}…", { v: update.latest }));
  try {
    await invoke("install_update", { url: update.installerUrl, name: update.installerName, force });
  } catch (err) {
    if (String(err) === "busy") $("#dlg-update-busy").showModal();
    else toast(t("Update failed: {err}", { err }));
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

// ------------------------------------------------------------ presets

// Saved jobs for the File Explorer menu. They live in the settings; the
// backend mirrors the visible ones to the registry for zcopier_shell.dll.
// The icons are the same shapes the DLL draws next to the menu entries.
const PRESET_ICONS = {
  copy: '<svg width="16" height="16" viewBox="0 0 16 16" aria-hidden="true"><path fill="none" stroke="currentColor" stroke-width="1.7" d="M5.85 1.85h8.3v8.3h-3.3"/><rect x="1.85" y="5.85" width="8.3" height="8.3" fill="none" stroke="currentColor" stroke-width="1.7"/></svg>',
  move: '<svg width="16" height="16" viewBox="0 0 16 16" aria-hidden="true"><path fill="currentColor" d="M1 6.4h7.6V2.6L15 8l-6.4 5.4V9.6H1z"/></svg>',
  now: '<svg width="14" height="14" viewBox="0 0 16 16" aria-hidden="true"><path fill="#e8a317" d="M9.6.8 2.8 9.2h4.5l-1.5 6 7.4-9H8.6l2-5.4z"/></svg>',
  end: '<svg width="14" height="14" viewBox="0 0 16 16" aria-hidden="true"><path fill="#2fa37f" d="M2 2h2.6L8 5.4 11.4 2H14L8 8zm0 6h2.6L8 11.4 11.4 8H14l-6 6z"/></svg>',
  top: '<svg width="14" height="14" viewBox="0 0 16 16" aria-hidden="true"><path fill="#2fa37f" d="M2 14h2.6L8 10.6l3.4 3.4H14L8 8zm0-6h2.6L8 4.6 11.4 8H14L8 2z"/></svg>',
};
const POSITIONS = [
  ["now", t("Start now"), t("Starts right away, even if another job is running")],
  ["end", t("End of queue"), t("Waits after the jobs already waiting")],
  ["top", t("Top of queue"), t("First of the waiting jobs: starts as soon as a slot is free")],
];
const POSITION_LABEL = Object.fromEntries(POSITIONS.map(([k, l]) => [k, l]));

let presetDraft = null; // the preset being added or changed
let presetEditing = -1; // its index, -1 for a new one
let presetMissing = []; // destination folders that don't exist

const escHtml = (s) => String(s).replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" })[c]);
const presets = () => (settingsCache.presets ||= []);

function presetAutoName(d) {
  const folder = d.dest.trim() ? baseName(d.dest.trim()) : "…";
  return d.kind === "move" ? t("Move to {folder}", { folder }) : t("Copy to {folder}", { folder });
}

async function savePresets() {
  await saveSettings();
  renderPresets();
}

async function checkPresetFolders() {
  const list = presets();
  const r = await invoke("folders_exist", { paths: list.map((p) => p.dest) }).catch(() => null);
  presetMissing = Array.isArray(r) ? r.map((ok) => !ok) : [];
  renderPresetList();
}

function renderPresetList() {
  const box = $("#preset-list");
  const list = presets();
  if (!list.length) {
    box.innerHTML = `<div class="pr-empty">${escHtml(t("No presets. The Zcopier submenu in File Explorer shows only the queue entries."))}</div>`;
    return;
  }
  box.innerHTML = list.map((p, i) => `
    <div class="pr-row${p.visible === false ? " off" : ""}${presetEditing === i && presetDraft ? " editing" : ""}">
      <div class="pr-ic" title="${escHtml(p.kind === "move" ? t("Move") : t("Copy"))}">${PRESET_ICONS[p.kind === "move" ? "move" : "copy"]}</div>
      <div>
        <div class="pr-name">${escHtml(p.name || p.dest)}</div>
        <div class="pr-meta">${escHtml(p.kind === "move" ? t("Move") : t("Copy"))} → ${escHtml(p.dest)}<span class="pr-tag">${PRESET_ICONS[p.position] || ""}${escHtml(POSITION_LABEL[p.position] || "")}</span></div>
        ${presetMissing[i] ? `<div class="pr-warn">${escHtml(t("This folder does not exist: the job would fail."))}</div>` : ""}
      </div>
      <div class="pr-acts">
        <button type="button" data-a="up" data-i="${i}" ${i ? "" : "disabled"} title="${escHtml(t("Move up"))}" aria-label="${escHtml(t("Move up"))}">${icon("up")}</button>
        <button type="button" data-a="down" data-i="${i}" ${i < list.length - 1 ? "" : "disabled"} title="${escHtml(t("Move down"))}" aria-label="${escHtml(t("Move down"))}">${icon("down")}</button>
        <button type="button" data-a="vis" data-i="${i}" title="${escHtml(p.visible === false ? t("Hidden in the menu") : t("Shown in the menu"))}" aria-label="${escHtml(t("Show in the menu"))}" aria-pressed="${p.visible !== false}">${icon(p.visible === false ? "eyeOff" : "eye")}</button>
        <button type="button" data-a="edit" data-i="${i}" title="${escHtml(t("Edit"))}" aria-label="${escHtml(t("Edit"))}">${icon("edit")}</button>
        <button type="button" data-a="del" data-i="${i}" title="${escHtml(t("Delete"))}" aria-label="${escHtml(t("Delete"))}">${icon("clear")}</button>
      </div>
    </div>`).join("");
}

function renderPresetForm() {
  const box = $("#preset-form");
  $("#preset-add").hidden = !!presetDraft;
  if (!presetDraft) { box.innerHTML = ""; return; }
  const d = presetDraft;
  box.innerHTML = `<div class="pr-form">
    <label class="field-label">${escHtml(t("1. Action"))}</label>
    <div class="pr-seg" role="radiogroup">
      <button type="button" data-kind="copy" class="${d.kind === "copy" ? "on" : ""}">${escHtml(t("Copy"))}</button>
      <button type="button" data-kind="move" class="${d.kind === "move" ? "on" : ""}">${escHtml(t("Move"))}</button>
    </div>
    <label class="field-label" for="preset-dest">${escHtml(t("2. Destination"))}</label>
    <div class="row" style="margin-top:0">
      <input type="text" id="preset-dest" spellcheck="false" placeholder="${escHtml(t("Pick a folder"))}" value="${escHtml(d.dest)}">
      <button type="button" id="preset-browse">${escHtml(t("Browse…"))}</button>
    </div>
    ${d.error ? `<p class="error">${escHtml(d.error)}</p>` : ""}
    <label class="field-label">${escHtml(t("3. Position in the queue"))}</label>
    <div class="pr-positions">${POSITIONS.map(([k, label, hint]) => `
      <label class="pr-pos${d.position === k ? " on" : ""}">
        <input type="radio" name="preset-pos" value="${k}" ${d.position === k ? "checked" : ""}>${PRESET_ICONS[k]}
        <span>${escHtml(label)}<small>${escHtml(hint)}</small></span>
      </label>`).join("")}
    </div>
    <label class="field-label" for="preset-name">${escHtml(t("Name in the menu"))}</label>
    <input type="text" id="preset-name" style="width:100%" value="${escHtml(d.name)}">
    <div class="pr-note">${escHtml(d.autoName ? t("Suggested automatically, change it if you like.") : t("Custom name."))}</div>
    <div class="row end">
      <button type="button" id="preset-cancel">${escHtml(t("Cancel"))}</button>
      <button type="button" class="primary" id="preset-save">${escHtml(presetEditing >= 0 ? t("Save changes") : t("Create preset"))}</button>
    </div>
  </div>`;
}

function renderPresets() {
  renderPresetList();
  renderPresetForm();
}

function editPreset(i) {
  const p = i >= 0 ? presets()[i] : null;
  presetEditing = i;
  presetDraft = p
    ? { kind: p.kind, dest: p.dest, position: p.position, name: p.name, visible: p.visible !== false, autoName: p.name === presetAutoName(p), error: "" }
    : { kind: "copy", dest: "", position: "end", name: "", visible: true, autoName: true, error: "" };
  if (presetDraft.autoName) presetDraft.name = presetAutoName(presetDraft);
  renderPresets();
  $("#preset-form").scrollIntoView({ block: "nearest" });
  if (!p) $("#preset-dest").focus();
}

$("#preset-add").onclick = () => editPreset(-1);

$("#preset-list").addEventListener("click", (e) => {
  const b = e.target.closest("button[data-a]");
  if (!b) return;
  const i = Number(b.dataset.i);
  const list = presets();
  switch (b.dataset.a) {
    case "up": [list[i - 1], list[i]] = [list[i], list[i - 1]]; [presetMissing[i - 1], presetMissing[i]] = [presetMissing[i], presetMissing[i - 1]]; break;
    case "down": [list[i + 1], list[i]] = [list[i], list[i + 1]]; [presetMissing[i + 1], presetMissing[i]] = [presetMissing[i], presetMissing[i + 1]]; break;
    case "vis": list[i].visible = list[i].visible === false; break;
    case "del":
      list.splice(i, 1);
      presetMissing.splice(i, 1);
      if (presetEditing === i) { presetDraft = null; presetEditing = -1; }
      else if (presetEditing > i) presetEditing--;
      break;
    case "edit": editPreset(i); return;
  }
  savePresets();
});

$("#preset-form").addEventListener("click", async (e) => {
  const d = presetDraft;
  if (!d) return;
  const kind = e.target.closest("[data-kind]");
  if (kind) {
    d.kind = kind.dataset.kind;
    if (d.autoName) d.name = presetAutoName(d);
    renderPresetForm();
    return;
  }
  switch (e.target.id) {
    case "preset-browse": {
      const folder = await invoke("pick_folder");
      if (folder && presetDraft === d) {
        d.dest = folder;
        d.error = "";
        if (d.autoName) d.name = presetAutoName(d);
        renderPresetForm();
      }
      break;
    }
    case "preset-cancel":
      presetDraft = null;
      presetEditing = -1;
      renderPresets();
      break;
    case "preset-save": {
      if (!d.dest.trim()) {
        d.error = t("Pick the destination folder.");
        renderPresetForm();
        return;
      }
      const p = { name: d.name.trim() || presetAutoName(d), kind: d.kind, dest: d.dest.trim(), position: d.position, visible: d.visible };
      if (presetEditing >= 0) presets()[presetEditing] = p; else presets().push(p);
      presetDraft = null;
      presetEditing = -1;
      await savePresets();
      checkPresetFolders();
      break;
    }
  }
});

$("#preset-form").addEventListener("input", (e) => {
  const d = presetDraft;
  if (!d) return;
  if (e.target.id === "preset-dest") {
    d.dest = e.target.value;
    d.error = "";
    if (d.autoName) {
      d.name = presetAutoName(d);
      const n = $("#preset-name");
      if (n) n.value = d.name;
    }
  } else if (e.target.id === "preset-name") {
    d.name = e.target.value;
    d.autoName = false;
  }
});

$("#preset-form").addEventListener("change", (e) => {
  const d = presetDraft;
  if (!d) return;
  if (e.target.name === "preset-pos") { d.position = e.target.value; renderPresetForm(); }
});

// Enter in a preset field must not close the Settings dialog.
$("#preset-form").addEventListener("keydown", (e) => {
  if (e.key === "Enter" && e.target.tagName === "INPUT") {
    e.preventDefault();
    $("#preset-save").click();
  }
});

/// "Manage presets..." in File Explorer: Settings, scrolled to the presets.
async function openPresetSettings() {
  if (!(await invoke("take_open_presets"))) return;
  if (document.body.classList.contains("compact")) await setCompact(false);
  if (!$("#dlg-settings").open) await openSettings();
  $("#presets-title").scrollIntoView({ block: "start" });
}
listen("open-presets", openPresetSettings);


refresh();
if (!tauri) setInterval(refresh, 250); // the preview has no queue events
invoke("get_settings").then((s) => {
  settingsCache = s;
  if (!(!tauri && urlTheme)) applyTheme(s.theme);
  // "Start in compact view" wins; otherwise the window opens in the view used last.
  if (s.startCompact || s.compact) setCompact(true, false);
  if (s.checkUpdates !== false) setTimeout(() => checkUpdate(false), 8000);
});
openPresetSettings();

// ------------------------------------------------------------ browser preview

// Simulated speed for the preview: the first job moves on with a speed that
// changes over time, and the graph starts already filled up to 42%.
// (A function, not a const: the first refresh runs before this part of the file.)
function fakeSimState() {
  return (fakeSimState.s ||= { t: 0, done: 0, speed: 0, at: 0 });
}
function fakeSpeed(t) {
  const slow = t % 17 > 9 && t % 17 < 11; // a run of small files
  return Math.max(30e6, (slow ? 140e6 : 390e6) + 80e6 * Math.sin(t / 2.3) + 35e6 * Math.sin(t * 1.7) + 20e6 * Math.sin(t * 5.1));
}
function fakeStep(dt) {
  const fakeSim = fakeSimState();
  fakeSim.t += dt;
  fakeSim.speed = fakeSpeed(fakeSim.t);
  fakeSim.done = Math.min(7.2e9, fakeSim.done + fakeSim.speed * dt);
  if (fakeSim.done >= 7.2e9) fakeSim.done = 0; // start over
}
function fakeQueue() {
  const fakeSim = fakeSimState();
  if (!fakeSim.at) {
    while (fakeSim.done < 3.1e9) {
      fakeStep(0.25);
      graphSample(1, fakeSim.done, 7.2e9, fakeSim.speed);
      graphSample("queue", fakeSim.done, 7.3e9, fakeSim.speed);
    }
  } else {
    fakeStep(Math.min(1, (performance.now() - fakeSim.at) / 1000));
  }
  fakeSim.at = performance.now();
  const q = fakeQueueStatic();
  for (const job of q.jobs) job.name = fakeSim.names?.[job.id] || "";
  q.jobs[1].defaultName = "Move to 2026"; // started from a preset
  const j = q.jobs[0];
  j.bytesDone = q.bytesDone = fakeSim.done;
  j.bytesPerSec = q.bytesPerSec = fakeSim.speed;
  q.overall = fakeSim.done / q.totalBytes;
  j.etaSecs = q.etaSecs = Math.round((7.2e9 - fakeSim.done) / fakeSim.speed);
  j.elapsedSecs = q.elapsedSecs = Math.round(fakeSim.t);
  // Waiting files follow the bytes copied (about 4 MB each in the preview).
  const started = Math.min(1840, Math.floor(fakeSim.done / 3.9e6));
  j.filesDone = started;
  j.filesWaiting = 1840 - started - 1;
  // The preview keeps its own file order so the arrows can be tried.
  const order = (fakeSim.order ||= Array.from({ length: 1840 }, (_, i) => i)).filter((n) => n > started);
  j.pendingFiles = order.slice(0, 100).map((n) => {
    const file = (o) => ({ index: n, ...o });
    return file(
n % 9 === 0
      ? { path: `C:\\Foto\\Vacanze 2026\\Video\\VID_${String(400 + n).padStart(4, "0")}.MP4`, size: 1.2e9 }
      : { path: `C:\\Foto\\Vacanze 2026\\IMG_${String(1441 + n).padStart(4, "0")}.CR3`, size: 45e6 + (n % 7) * 1.3e6 });
  });
  j.current = `C:\\Foto\\Vacanze 2026\\IMG_${String(1441 + started).padStart(4, "0")}.CR3`;
  j.currentBytes = (fakeSim.done % 3.9e6) / 3.9e6 * 48e6;
  return q;
}

function fakeInvoke(cmd, args) {
  if (cmd === "get_queue") return Promise.resolve(fakeQueue());
  if (cmd === "move_file") {
    const o = fakeSimState().order || [];
    const at = o.indexOf(args.file), to = at + args.delta;
    if (at >= 0 && to >= 0 && to < o.length) [o[at], o[to]] = [o[to], o[at]];
    return Promise.resolve(true);
  }
  if (cmd === "rename_job") {
    (fakeSimState().names ||= {})[args.id] = args.name;
    return Promise.resolve(true);
  }
  return fakeInvokeRest(cmd);
}

function fakeQueueStatic() {
  return {
    version: 1, paused: false, maxParallel: 1, overall: 0.42, totalBytes: 7.3e9, bytesDone: 3.1e9, bytesPerSec: 412e6, etaSecs: 11, etaPartial: true, elapsedSecs: 83,
    jobs: [
      { id: 1, kind: "copy", sources: ["C:\\Foto\\Vacanze 2026", "C:\\Foto\\Natale"], dest: "E:\\Backup\\Foto", conflict: "rename", status: "running", phase: "copying", totalFiles: 1840, totalBytes: 7.2e9, filesDone: 790, bytesDone: 3.1e9, filesSkipped: 0, current: "C:\\Foto\\Vacanze 2026\\IMG_2231.CR3", currentBytes: 31e6, currentSize: 48e6, elapsedSecs: 83, bytesPerSec: 412e6, etaSecs: 10, failures: [], failureCount: 0 },
      { id: 2, kind: "move", sources: ["D:\\Download\\Ubuntu-26.04.iso", "D:\\Download\\Win11_24H2.iso", "D:\\Download\\driver"], dest: "F:\\Archivio", conflict: "ask", status: "queued", phase: "waiting", totalFiles: 0, totalBytes: 0, filesDone: 0, bytesDone: 0, filesSkipped: 0, current: "", bytesPerSec: 0, etaSecs: null, failures: [], failureCount: 0 },
      { id: 3, kind: "copy", sources: ["C:\\Progetti"], dest: "\\\\nas\\condivisa", conflict: "rename", status: "failed", phase: "finished", totalFiles: 12, totalBytes: 4e6, filesDone: 12, bytesDone: 4e6, filesSkipped: 1, current: "", elapsedSecs: 4, bytesPerSec: 0, etaSecs: null, failures: [{ path: "C:\\Progetti\\db.lock", error: "Il file è in uso da un altro processo." }], failureCount: 1 },
    ],
  };
}

function fakeInvokeRest(cmd) {
  if (cmd === "get_default_handler") return Promise.resolve(false);
  if (cmd === "get_settings") return Promise.resolve({ defaultConflict: "ask", maxParallel: 1, closeToTray: true, parallelByDisk: false, compact: false, startCompact: false, checkUpdates: true, language: "auto", theme: "auto", speedGraph: true, onStart: "notify", onFinish: "notify", onFinishErrors: "open", presets: [
    { name: "Copy to Backup", kind: "copy", dest: "E:\\Backup", position: "now", visible: true },
    { name: "Move to 2026", kind: "move", dest: "D:\\Archive\\2026", position: "end", visible: true },
    { name: "Move to NAS photos", kind: "move", dest: "\\\\NAS\\photos\\Trips", position: "top", visible: true },
  ] });
  if (cmd === "get_autostart") return Promise.resolve(false);
  if (cmd === "app_version") return Promise.resolve("0.1.0");
  if (cmd === "check_update") return Promise.resolve({ current: "0.1.0", latest: "0.2.0", available: true, notes: "", pageUrl: "", installerUrl: "https://x", installerName: "Zcopier_0.2.0_x64-setup.exe" });
  if (cmd === "shell_status") return Promise.resolve({ dllFound: true, installed: false, dllPath: "" });
  if (cmd === "folders_exist") return Promise.resolve([true, true, false]);
  if (cmd === "take_open_presets") return Promise.resolve(new URLSearchParams(location.search).has("presets"));
  if (cmd.startsWith("pick_")) return Promise.resolve(cmd === "pick_folder" ? null : []);
  return Promise.resolve(true);
}
