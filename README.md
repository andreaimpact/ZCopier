# Zcopier

Gestore di copia e spostamento file per Windows, con una **coda di job modificabile**
e l'integrazione in **Esplora risorse** (menu del tasto destro e trascinamento col tasto destro).

Il motore di copia parte da [BetterCopy](https://github.com/articulite/BetterCopy) (MIT):
copia in parallelo con concorrenza regolata in automatico sul tipo di disco
(NVMe/SSD, HDD, USB, rete).

## Cosa fa

- **Coda di job**: ogni copia o spostamento diventa un job. Puoi riordinarli trascinandoli
  (o con le frecce), mettere in pausa e riprendere, trattenere un job in coda, annullarlo,
  toglierlo dalla lista, riprovarlo se è fallito e aggiungerne di nuovi.
  Un job in pausa libera il posto, quindi parte il successivo.
- **Pausa vera**: la pausa ferma il trasferimento anche a metà file, senza perdere quanto già scritto.
- **File già esistenti**: di serie Zcopier **chiede cosa fare** (con dimensioni e date dei due file
  e "fai lo stesso per tutti"). Per ogni job puoi invece scegliere una regola fissa: tenere entrambi
  (rinomina in `nome (2).ext`), saltare, sovrascrivere sempre o solo se l'origine è più recente.
- **Spostamenti istantanei** sullo stesso volume (rinomina l'intera cartella quando possibile).
  Tra volumi diversi copia, verifica la dimensione e solo dopo cancella l'origine.
- **Avanzamento**: per ogni job due barre (job e file corrente), file, byte, velocità,
  tempo trascorso e rimanente, errori per file. In alto una barra per **tutta la coda**
  con tempo trascorso e rimanente complessivi; la stessa barra sul pulsante della barra delle applicazioni.
- **Vista compatta**: il pulsante **Compatta** riduce la finestra a due barre, totale della coda e job in corso,
  con pulsanti a icona e la coda dei job rimanenti (chiusa di default, si apre con un clic).
  La scelta resta salvata.
- **Dischi in parallelo** (opzione): i job su dischi diversi da quelli già in uso partono subito,
  senza aspettare il loro turno.
- **Più destinazioni**: nel nuovo job (e in "Copia con Zcopier…" da Esplora risorse) puoi scegliere
  più cartelle: Zcopier crea un job per destinazione e li esegue in parallelo.
- **Mini grafico della velocità**: mentre copia, passando il mouse sul pulsante di Zcopier
  nella barra delle applicazioni l'anteprima mostra il grafico velocità/avanzamento con
  percentuale, velocità e tempo rimanente.
- **Area di notifica**: chiudendo la finestra Zcopier resta nell'area di notifica (opzione),
  con menu Apri / Pausa coda / Esci e avanzamento nel tooltip. Opzione per avviarlo con Windows.

- **Aggiornamenti**: all'avvio (opzione) e da ⚙ Impostazioni → *Cerca aggiornamenti* Zcopier controlla
  le release su GitHub; se c'è una versione nuova compare un avviso con **Installa**, che scarica
  l'installer, chiude Zcopier e lo avvia.

## Integrazione con Esplora risorse

Le voci dirette (**… con Zcopier**) avviano il job subito, anche se un altro è in corso.
Nel sottomenu **Zcopier** trovi le stesse azioni **in fondo alla coda** (aspettano il loro turno)
o **in cima alla coda** (partono appena si libera un posto), sia per la copia sia per lo spostamento.

| Dove | Voci |
| --- | --- |
| Tasto destro su file, cartelle, unità | **Copia con Zcopier…**, **Sposta con Zcopier…** (scegli la cartella di destinazione), sottomenu **Zcopier** con le versioni in fondo / in cima alla coda |
| Tasto destro su una cartella, dopo Ctrl+C o Ctrl+X | nel sottomenu **Zcopier**: incolla qui dentro (subito, in fondo, in cima) |
| Tasto destro sullo sfondo di una cartella, dopo Ctrl+C o Ctrl+X | **Incolla con Zcopier**, sottomenu **Zcopier** con incolla in fondo / in cima alla coda (spostano se avevi fatto Ctrl+X) |
| Trascinamento col **tasto destro**, al rilascio | **Copia qui con Zcopier**, **Sposta qui con Zcopier**, sottomenu **Zcopier, in fondo alla coda** e **Zcopier, in cima alla coda** |

**Al posto di Windows** (⚙ Impostazioni → Esplora risorse → *Usa Zcopier al posto di Windows*):
il normale trascinamento col tasto sinistro e Ctrl+V passano da Zcopier, con le stesse regole
di Esplora risorse (stessa unità = sposta, unità diversa = copia, Ctrl forza la copia, Maiusc lo
spostamento). Alt (collegamento) e i trascinamenti da percorsi non su disco restano a Windows.

L'estensione è registrata solo per l'utente corrente (HKCU), senza permessi di amministratore,
e non esegue copie dentro Esplora risorse: passa il lavoro a `zcopier.exe`, che lo aggiunge alla coda
dell'istanza già aperta. Su Windows 11 le voci sono nel menu classico, sotto **Mostra altre opzioni**.

## Installazione e prova

Ogni push compila Zcopier su GitHub Actions (Windows) e pubblica due artifact:

- **Zcopier-installer**: installer NSIS per l'utente corrente, che registra anche l'estensione.
- **Zcopier-portable**: cartella con `zcopier.exe`, `zcopier_shell.dll` e gli script
  `install.ps1` / `uninstall.ps1` per attivare o disattivare l'integrazione.

L'integrazione si può attivare e disattivare anche dall'app: **⚙ Impostazioni → Esplora risorse**.

Riga di comando:

```text
zcopier.exe copy [--conflict ask|rename|skip|overwrite|overwrite-if-newer] [--top|--now] <sorgenti...> <destinazione>
zcopier.exe move [--ask-dest] [--top|--now] <sorgenti...>
zcopier.exe --minimized          (avvio ridotto, usato dall'avvio automatico)
zcopier.exe --job <file.zcj>
```

## Struttura

```text
crates/zcopier_core   motore di copia (su BetterCopy), coda dei job, formato dei job file
crates/zcopier_shell  DLL COM per Esplora risorse (IShellExtInit + IContextMenu)
app/                  app Tauri 2: finestra della coda (app/ui) e backend (app/src-tauri)
```

Compilare su Windows (servono Rust stable e i C++ Build Tools di Visual Studio):

```powershell
cargo test --workspace
cargo build --release --workspace   # target\release\zcopier.exe e zcopier_shell.dll
```

## Allineamento con BetterCopy

Profiler dei dischi e scansione dei file arrivano direttamente da BetterCopy come dipendenza Cargo
fissata a un commit; il motore di copia vero e proprio è la versione di Zcopier (con pausa e conflitti).
Ogni giorno un workflow controlla BetterCopy e, se il motore è cambiato, apre una PR di aggiornamento
con l'elenco delle modifiche e la CI Windows. Quando la PR viene unita parte da sola una nuova release
(versione patch successiva), che l'app trova con *Cerca aggiornamenti*. Dettagli in [UPSTREAM.md](UPSTREAM.md).

Una release si pubblica anche a mano: *Actions → Release → Run workflow*, con la versione voluta
(vuoto = patch successiva). Il workflow aggiorna la versione nel progetto, compila, crea il tag
e pubblica installer e zip portabile.

## Note

- Per aggiornare o cancellare `zcopier_shell.dll` dopo averla usata, riavvia Esplora risorse:
  Windows la tiene caricata finché il processo è vivo.
- Le voci nel menu moderno di Windows 11 (non solo in "Mostra altre opzioni") richiedono
  un pacchetto MSIX firmato e sono previste per una versione successiva.

## Licenza

MIT. Il motore deriva da BetterCopy, © BetterCopy Contributors, MIT (vedi `LICENSE-BetterCopy`).
