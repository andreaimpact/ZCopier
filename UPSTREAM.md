# Allineamento con BetterCopy

Zcopier usa il motore di [BetterCopy](https://github.com/articulite/BetterCopy) (MIT) e lo segue
man mano che viene aggiornato.

## Cosa viene da BetterCopy e come

| Parte a monte | In Zcopier | Come arriva |
| --- | --- | --- |
| `better_copy_core/src/profiler.rs` (tipo di disco, concorrenza) | `zcopier_core::profiler` | dipendenza Cargo, **così com'è** |
| `better_copy_core/src/walker.rs` (elenco dei file, percorsi lunghi, copia su sé stessi) | `zcopier_core::walker` | dipendenza Cargo, **così com'è** |
| `better_copy_core/src/engine.rs` (copia in parallelo) | `crates/zcopier_core/src/engine.rs` | **riscritto** (pausa, regole sui conflitti, coda, avanzamento per file): le modifiche a monte si portano a mano |
| `better_copy_core/src/trigger.rs`, GUI, `bcopy` | non usati | Zcopier si integra con Esplora risorse tramite la sua DLL COM |

La revisione di BetterCopy è fissata in un solo punto, `crates/zcopier_core/Cargo.toml`:

```toml
better_copy_core = { git = "https://github.com/articulite/BetterCopy", rev = "<commit>" }
```

## Aggiornamento automatico

Il workflow [`bettercopy-sync.yml`](.github/workflows/bettercopy-sync.yml) gira ogni giorno
(e a mano da *Actions → BetterCopy sync → Run workflow*, anche verso un ref preciso):

1. controlla se a monte ci sono commit nuovi in `better_copy_core/` (i commit solo di README o benchmark non contano);
2. se ci sono, aggiorna la revisione e `Cargo.lock` e apre (o aggiorna) la PR dal branch `bettercopy/update`,
   assegnata a te con richiesta di revisione (quindi arriva la notifica di GitHub), con l'elenco dei commit, i file cambiati e, se `engine.rs` è cambiato, il suo diff e l'etichetta `engine-port-needed`;
3. avvia la CI Windows su quel branch: build, test del motore su NTFS, test COM della DLL, installer.

Se la CI è verde e non c'è `engine-port-needed`, la PR si può unire così com'è.
Con `engine-port-needed`, prima di unire si portano in `engine.rs` di Zcopier le modifiche a monte che servono
(il diff è nella descrizione della PR), oppure si scrive nella PR perché non servono.

Quando una PR di aggiornamento viene unita, il workflow [`release.yml`](.github/workflows/release.yml)
pubblica da solo una nuova versione di Zcopier (patch successiva) con l'installer: le app installate la
trovano con *Cerca aggiornamenti* e la propongono.

Lo stesso controllo si lancia in locale con `scripts/bettercopy-sync.sh [ref]`.

### Impostazione richiesta sul repository

Perché il workflow possa aprire la PR, in *Settings → Actions → General → Workflow permissions*
va attivato **Allow GitHub Actions to create and approve pull requests**.
