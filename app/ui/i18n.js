"use strict";

// Interface languages. English is the source text: every string shown to the
// user is written in English and translated through these tables.
// To add a language, add a table to TRANSLATIONS and its name to
// `Language` in app/src-tauri/src/main.rs.

const TRANSLATIONS = {
  it: {
    // Plain text: text nodes, titles, labels, and strings passed to t().
    text: {
      "No transfers in the queue": "Nessun trasferimento in coda",
      "Add a new job to the queue": "Aggiungi un nuovo job alla coda",
      "+ New job": "+ Nuovo job",
      "Pause the whole queue": "Mette in pausa tutta la coda",
      "Pause queue": "Pausa coda",
      "Remove finished jobs from the list": "Toglie dalla lista i job conclusi",
      "Clear finished": "Pulisci conclusi",
      "Show the queue in a small window": "Mostra la coda in una finestra piccola",
      "Open folder": "Apri cartella",
      "1 file": "1 file",
      "{n} files": "{n} file",
      "{size} transferred": "{size} trasferiti",
      "Compact": "Compatta",
      "Settings": "Impostazioni",
      "Later": "Più tardi",
      "Install": "Installa",
      "What's new": "Novità",
      "Compact view": "Vista compatta",
      "New job": "Nuovo job",
      "Full view": "Vista estesa",
      "Total": "Totale",
      "Pause": "Pausa",
      "Cancel the job": "Annulla il job",
      "Progress of the whole queue": "Avanzamento di tutta la coda",
      "Whole queue": "Tutta la coda",
      "Transfer queue": "Coda dei trasferimenti",
      "The queue is empty": "La coda è vuota",
      "Operation": "Operazione",
      "Copy": "Copia",
      "Move": "Sposta",
      "Items": "Da copiare",
      "Add files…": "Aggiungi file…",
      "Add folders…": "Aggiungi cartelle…",
      "Destination": "Destinazione",
      "Destination folder": "Cartella di destinazione",
      "Browse…": "Sfoglia…",
      "Copy the same files to other folders too": "Copia gli stessi file anche in altre cartelle",
      "+ Another destination…": "+ Altra destinazione…",
      "One job per destination, run in parallel": "Un job per destinazione, eseguiti in parallelo",
      "If a file already exists": "Se un file esiste già",
      "When": "Quando farlo",
      "Top of queue (starts as soon as a slot is free)": "In cima alla coda (parte appena si libera un posto)",
      "Start now, even if another job is running": "Avvia subito, anche se c'è già un job in corso",
      "Cancel": "Annulla",
      "Add to queue": "Aggiungi alla coda",
      "Default rule when a file already exists": "Regola predefinita se un file esiste già",
      "Jobs running at the same time": "Job eseguiti contemporaneamente",
      "1 (recommended)": "1 (consigliato)",
      "Start jobs on disks not already in use right away, in parallel": "Avvia subito, in parallelo, i job su dischi diversi da quelli già in uso",
      "Startup and closing": "Avvio e chiusura",
      "Start Zcopier with Windows (minimized to the notification area)": "Avvia Zcopier con Windows (ridotto nell'area di notifica)",
      "Start in compact view": "Avvia nella vista compatta",
      "Show the transfer speed as a graph behind the progress bars": "Mostra la velocità di trasferimento come grafico dietro le barre di avanzamento",
      "Closing the window keeps Zcopier in the notification area instead of exiting": "Chiudendo la finestra, riducila nell'area di notifica invece di uscire",
      "When the copy starts": "All'avvio della copia",
      "When a job starts and nothing else was running": "Quando parte un job e non ne era in corso nessun altro",
      "Rename": "Rinomina",
      "Job name": "Nome del job",
      "Double-click to rename": "Doppio clic per rinominare",
      "Enter to keep, Esc to go back. Leave it empty for the default name.": "Invio per confermare, Esc per annullare. Lascia vuoto per il nome predefinito.",
      "When the copy finishes": "Al termine della copia",
      "When all jobs are done": "Quando tutti i job sono finiti",
      "When some files could not be transferred": "Quando alcuni file non sono stati trasferiti",
      "Show a notification": "Mostra una notifica",
      "Open Zcopier": "Apri Zcopier",
      "Do nothing": "Non fare niente",
      "File Explorer": "Esplora risorse",
      "Checking…": "Controllo in corso…",
      "Turn on integration": "Attiva integrazione",
      "Turn off": "Disattiva",
      "Use Zcopier instead of Windows to copy and move (normal drag and drop and Ctrl+V in File Explorer)": "Usa Zcopier al posto di Windows per copiare e spostare (trascinamento normale e Ctrl+V in Esplora risorse)",
      "To use Windows once, drag with the right button and pick the Windows entries. Needs the integration turned on.": "Per usare Windows una volta, trascina col tasto destro e scegli le voci di Windows. Serve l'integrazione attiva.",
      "Updates": "Aggiornamenti",
      "Check for updates": "Cerca aggiornamenti",
      "Check for updates at startup": "Cerca aggiornamenti all'avvio",
      "Close": "Chiudi",
      "The file already exists": "Il file esiste già",
      "Size": "Dimensione",
      "Modified": "Modificato",
      "New (source)": "Nuovo (origine)",
      "Existing (destination)": "Esistente (destinazione)",
      "Do the same for the other conflicts in this job": "Fai lo stesso per gli altri conflitti di questo job",
      "The originals are deleted only at the end, after each copied file has been checked at the destination. Files that are skipped or fail stay where they are.": "Gli originali vengono eliminati solo alla fine, dopo aver verificato ogni file copiato nella destinazione. I file saltati o non riusciti restano dove sono.",
      "This is a move: skipping leaves the original where it is. Replace and Keep both delete it from the source at the end of the job.": "È uno spostamento: se salti, l'originale resta dov'è. Con Sostituisci e Tieni entrambi viene eliminato dall'origine alla fine del job.",
      "Same size and same date: probably the same file.": "Stessa dimensione e stessa data: probabilmente è lo stesso file.",
      "{n} bytes": "{n} byte",
      "Cancel the job…": "Annulla il job…",
      "Cancel this job?": "Annullare questo job?",
      "Cancel and remove this job?": "Annullare e togliere questo job dalla lista?",
      "Keep going": "Continua",
      "Cancel and remove": "Annulla e togli",
      "The copy is complete and the originals are being deleted from the source. Cancelling now doesn't bring them back.": "La copia è completa e gli originali vengono eliminati dall'origine. Annullare adesso non li fa tornare.",
      "Nothing is deleted from the source: the originals are only deleted when the whole job has finished. Files already copied stay in {dest}.": "Dall'origine non viene eliminato niente: gli originali si eliminano solo quando tutto il job è finito. I file già copiati restano in {dest}.",
      "Files already copied stay in {dest}. The rest isn't copied.": "I file già copiati restano in {dest}. Il resto non viene copiato.",
      "1 job with errors": "1 job con errori",
      "{n} jobs with errors": "{n} job con errori",
      "1 completed": "1 completato",
      "{n} completed": "{n} completati",
      "1 cancelled": "1 annullato",
      "{n} cancelled": "{n} annullati",
      "Finished:": "Coda conclusa:",
      "Skip": "Salta",
      "Keep both": "Tieni entrambi",
      "Replace if newer": "Sostituisci se più recente",
      "Replace": "Sostituisci",
      "Transfers are in progress": "Ci sono trasferimenti in corso",
      "To install the update Zcopier closes: running jobs are stopped and queued jobs don't start.": "Per installare l'aggiornamento Zcopier si chiude: i job in corso vengono interrotti e quelli in coda non partono.",
      "Install later": "Installa più tardi",
      "Stop and install": "Interrompi e installa",
      "If you exit Zcopier now, running jobs are stopped and queued jobs don't start.": "Se esci da Zcopier adesso, i job in corso vengono interrotti e quelli in coda non partono.",
      "Keep open": "Resta aperto",
      "Stop and exit": "Interrompi ed esci",
      "Drag to reorder": "Trascina per riordinare",
      "Open the destination folder": "Apri la cartella di destinazione",
      "Presets": "Preset",
      "Saved jobs for the File Explorer menu: right-click → Zcopier. The order here is the order in the menu; the eye hides a preset without deleting it.": "Job salvati per il menu di Esplora risorse: clic destro → Zcopier. L'ordine qui è l'ordine nel menu; l'occhio nasconde un preset senza eliminarlo.",
      "+ Add preset": "+ Aggiungi preset",
      "Start now": "Avvia subito",
      "End of queue": "In fondo alla coda",
      "Top of queue": "In cima alla coda",
      "Starts right away, even if another job is running": "Parte subito, anche se un altro job è in corso",
      "Waits after the jobs already waiting": "Aspetta dopo i job già in attesa",
      "First of the waiting jobs: starts as soon as a slot is free": "Primo dei job in attesa, parte appena c'è posto",
      "Move to {folder}": "Sposta in {folder}",
      "Copy to {folder}": "Copia in {folder}",
      "No presets. The Zcopier submenu in File Explorer shows only the queue entries.": "Nessun preset. Il sottomenu Zcopier mostra solo le voci di coda.",
      "This folder does not exist: the job would fail.": "Questa cartella non esiste: il job non riuscirebbe.",
      "Hidden in the menu": "Nascosto nel menu",
      "Shown in the menu": "Visibile nel menu",
      "Show in the menu": "Mostra nel menu",
      "Edit": "Modifica",
      "Delete": "Elimina",
      "1. Action": "1. Azione",
      "2. Destination": "2. Destinazione",
      "3. Position in the queue": "3. Posizione nella coda",
      "Pick a folder": "Scegli una cartella",
      "Name in the menu": "Nome nel menu",
      "Suggested automatically, change it if you like.": "Proposto in automatico, modificalo se vuoi.",
      "Custom name.": "Nome personalizzato.",
      "Save changes": "Salva modifiche",
      "Create preset": "Crea preset",
      "Pick the destination folder.": "Scegli la cartella di destinazione.",
      "Move up": "Sposta su",
      "Move down": "Sposta giù",
      "Resume": "Riprendi",
      "Queue again": "Rimetti in coda",
      "Retry": "Riprova",
      "Remove from the list": "Togli dalla lista",
      "Ask me": "Chiedi cosa fare",
      "Queued": "In coda",
      "Held": "Trattenuto",
      "Running": "In corso",
      "Paused": "In pausa",
      "Done": "Completato",
      "With errors": "Con errori",
      "Cancelled": "Annullato",
      "{first} and {n} more": "{first} e altri {n}",
      "1 job to complete": "1 job da completare",
      "{n} jobs to complete": "{n} job da completare",
      "queue paused": "coda in pausa",
      "All jobs have finished": "Tutti i job sono conclusi",
      "Resume queue": "Riprendi coda",
      "Complete": "Completata",
      "{done} of {total} so far": "{done} di {total} finora",
      "{done} of {total}": "{done} di {total}",
      "elapsed {time}": "trascorso {time}",
      "took {time}": "durata {time}",
      "at least {time} left": "mancano almeno {time}",
      "{time} left": "mancano {time}",
      "{n} in parallel": "{n} in parallelo",
      "Queue empty": "Coda vuota",
      "Drop files or folders here, or use +": "Trascina qui file o cartelle, oppure usa +",
      "Scanning…": "Analisi…",
      "Waiting for an answer": "Domanda in attesa",
      "Queue: 1 job left": "Coda: 1 job rimanente",
      "Queue: {n} jobs left": "Coda: {n} job rimanenti",
      "Queue": "Coda",
      "Whole-queue bar": "Barra di tutta la coda",
      "Speed graph": "Grafico della velocità",
      "Thick bar": "Barra spessa",
      "Copy sooner": "Copia prima",
      "Copy later": "Copia dopo",
      "File": "File",
      "Folder": "Cartella",
      "1 job": "1 job",
      "{n} jobs": "{n} job",
      "1 item": "1 elemento",
      "{n} items": "{n} elementi",
      "{n} items picked": "{n} elementi scelti",
      "1 file waiting": "1 file in attesa",
      "{n} files waiting": "{n} file in attesa",
      "copying {pct}": "in copia {pct}",
      "… and 1 more file": "… e un altro file",
      "… and {n} more files": "… e altri {n} file",
      "… and {n} more files (the list shows the next {shown})": "… e altri {n} file (la lista mostra i prossimi {shown})",
      "The files inside folders show up when the job starts.": "I file dentro le cartelle si vedono quando il job parte.",
      "{n} finished": "{n} conclusi",
      "Question": "Domanda",
      "Hold (don't start)": "Trattieni (non avviare)",
      "Cancel and remove from the list": "Annulla e togli dalla lista",
      "Cleaning up source…": "Pulizia origine…",
      "{done} of {total} files": "{done} di {total} file",
      "{n} skipped": "{n} saltati",
      "1 item not transferred": "1 elemento non trasferito",
      "{n} items not transferred": "{n} elementi non trasferiti",
      "Hold": "Trattieni",
      "Don't start until resumed": "Non avviare finché non lo riprendi",
      "newer": "più recente",
      "older": "più vecchio",
      "Nothing yet. Add files or folders, or drop them on the window.": "Nessun elemento. Aggiungi file o cartelle, o trascinali sulla finestra.",
      "Remove": "Togli",
      "Remove this destination": "Togli questa destinazione",
      "zcopier_shell.dll is not in the program folder, so the context menu is not available.": "Il file zcopier_shell.dll non è nella cartella del programma, quindi il menu contestuale non è disponibile.",
      "On: Zcopier is in the right-click menu and in right-button drag and drop. On Windows 11 it is under “Show more options”.": "Attiva: trovi Zcopier nel menu del tasto destro e nel trascinamento col tasto destro. Su Windows 11 è sotto «Mostra altre opzioni».",
      "Off. Turning it on adds Zcopier to the File Explorer right-click menu (for your user only, no admin rights needed).": "Non attiva. Attivandola, Zcopier compare nel menu del tasto destro di Esplora risorse (solo per il tuo utente, senza permessi di amministratore).",
      "Turn on the File Explorer integration too, otherwise Windows doesn't call Zcopier.": "Attiva anche l'integrazione con Esplora risorse, altrimenti Windows non chiama Zcopier.",
      "Integration turned on. If you don't see the entries, reopen File Explorer.": "Integrazione attivata. Se non vedi le voci, riapri Esplora risorse.",
      "Integration turned off.": "Integrazione disattivata.",
      "Version {v} is available.": "È disponibile la versione {v}.",
      "Zcopier is up to date.": "Zcopier è aggiornato.",
      "Install {v}": "Installa la {v}",
      "Downloading Zcopier {v}…": "Scarico Zcopier {v}…",
      "Update failed: {err}": "Aggiornamento non riuscito: {err}",
      "Language": "Lingua",
      "Automatic (Windows language)": "Automatica (lingua di Windows)",
      "Theme": "Tema",
      "Automatic (Windows setting)": "Automatico (impostazione di Windows)",
      "Light": "Chiaro",
      "Dark": "Scuro"
    },
    // Elements marked data-i18n, matched on their (whitespace-normalised) inner HTML.
    html: {
      "Drop files or folders here, use <b>+ New job</b>, or right-click in File Explorer and pick <b>Zcopier</b>. Dragging with the right button offers <b>Copy here with Zcopier</b> and the <b>Zcopier</b> queue submenus.": "Trascina qui file o cartelle, usa <b>+ Nuovo job</b>, oppure in Esplora risorse fai clic destro e scegli <b>Zcopier</b>. Trascinando col tasto destro trovi <b>Copia qui con Zcopier</b> e i sottomenu <b>Zcopier</b> per la coda.",
      "<b>Zcopier <span id=\"upd-banner-ver\"></span></b> is available.": "È disponibile <b>Zcopier <span id=\"upd-banner-ver\"></span></b>.",
      "<b class=\"ask-name\"></b> is already in <span class=\"ask-dir\"></span>.": "<b class=\"ask-name\"></b> è già presente in <span class=\"ask-dir\"></span>.",
      "Installed version: <span id=\"upd-current\"></span>. <span id=\"upd-status\"></span>": "Versione installata: <span id=\"upd-current\"></span>. <span id=\"upd-status\"></span>"
    },
  },
};

let LANG = "en";
let LOCALE = "en-US";
let DECIMAL = ".";

/// Translates `s` (English) into the interface language and fills {placeholders}.
function t(s, vars) {
  const table = TRANSLATIONS[LANG];
  let r = (table && table.text[s]) || s;
  if (vars) r = r.replace(/\{(\w+)\}/g, (m, k) => (k in vars ? String(vars[k]) : m));
  return r;
}

function translateDom(root) {
  const table = TRANSLATIONS[LANG];
  if (!table) return;
  const norm = (x) => x.replace(/\s+/g, " ").trim();
  root.querySelectorAll("[data-i18n]").forEach((el) => {
    const it = table.html[norm(el.innerHTML)];
    if (it) el.innerHTML = it;
    el.dataset.i18nDone = "";
  });
  const walk = (node) => {
    if (node.nodeType === Node.TEXT_NODE) {
      const raw = node.nodeValue;
      const key = raw.trim();
      if (key && table.text[key]) node.nodeValue = raw.replace(key, table.text[key]);
      return;
    }
    if (node.nodeType !== Node.ELEMENT_NODE && node.nodeType !== Node.DOCUMENT_FRAGMENT_NODE) return;
    if (node.nodeType === Node.ELEMENT_NODE) {
      if (node.hasAttribute("data-i18n") || node.tagName === "SCRIPT" || node.tagName === "STYLE") return;
      for (const a of ["title", "aria-label", "placeholder"]) {
        const v = node.getAttribute(a);
        if (v && table.text[v]) node.setAttribute(a, table.text[v]);
      }
      if (node.tagName === "TEMPLATE") walk(node.content);
    }
    for (const c of node.childNodes) walk(c);
  };
  walk(root);
}

(async () => {
  const tauri = window.__TAURI__;
  let lang = "en";
  try {
    const forced = new URLSearchParams(location.search).get("lang");
    lang = forced || (tauri ? await tauri.core.invoke("get_language") : (navigator.language || "en").slice(0, 2));
  } catch (_) {
    lang = "en";
  }
  LANG = TRANSLATIONS[lang] ? lang : "en";
  LOCALE = LANG === "it" ? "it-IT" : "en-US";
  DECIMAL = LANG === "it" ? "," : ".";
  document.documentElement.lang = LANG;
  translateDom(document.body);
  const s = document.createElement("script");
  s.src = "main.js";
  document.body.append(s);
})();
