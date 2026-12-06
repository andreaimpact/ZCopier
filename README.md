# Zcopier

A file copy and move manager for Windows with an **editable job queue** and
**File Explorer integration** (right-click menu and right-button drag and drop).

The copy engine builds on [BetterCopy](https://github.com/articulite/BetterCopy) (MIT):
parallel copying with concurrency tuned automatically to the kind of drive
(NVMe/SSD, HDD, USB, network). Zcopier follows BetterCopy as it evolves, see
[Keeping up with BetterCopy](#keeping-up-with-bettercopy).

The interface is in English and Italian: it follows the Windows display language,
or the choice in ⚙ Settings → Language. The File Explorer entries follow the same setting.

## Features

- **Job queue**: every copy or move becomes a job. Reorder jobs by dragging them
  (or with the arrows), pause and resume, hold a job in the queue, cancel it,
  remove it from the list, retry it if it failed, and add new ones.
  A paused job frees its slot, so the next one starts.
- **Real pause**: pausing stops the transfer even in the middle of a file, without losing what was written.
- **Existing files**: by default Zcopier **asks what to do** (showing size and date of both files,
  with "do the same for all"). Each job can use a fixed rule instead: keep both
  (rename to `name (2).ext`), skip, always overwrite, or overwrite only if the source is newer.
- **Instant moves** on the same volume (renames the whole folder when possible).
  Across volumes it copies, checks the size, and only then deletes the source.
- **Progress**: two bars per job (job and current file), files, bytes, speed,
  elapsed and remaining time, per-file errors. At the top a bar for the **whole queue**
  with overall elapsed and remaining time; the same bar on the taskbar button.
- **Compact view**: two bars, queue total and current job,
  icon buttons and the rest of the queue (collapsed by default). The choice is remembered.
- **Parallel disks** (option): jobs on disks not used by running jobs start right away.
- **Multiple destinations**: a new job (and "Copy with Zcopier…" in Explorer) can target
  several folders; Zcopier creates one job per destination and runs them in parallel.
- **Speed mini chart**: while copying, the taskbar thumbnail shows a speed/progress chart
  with percentage, speed and remaining time.
- **Notification area**: closing the window keeps Zcopier in the notification area (option),
  with Open / Pause queue / Exit and progress in the tooltip. Option to start with Windows.
- **Presets** (⚙ Settings → Presets): save the jobs you run often, such as "Move to `D:\Archive`,
  top of the queue". Each preset has an action (copy or move), a destination folder and a position
  in the queue (no queue, end, top). Presets appear
  at the top of the **Zcopier** submenu in File Explorer, in the order of the settings.
- **Rename a job** in the queue: double-click its name (or the pencil next to it), type, Enter.
  The name is only a label; leave it empty to get the default name back. Jobs started from a preset
  are named after the preset.
- **When the copy starts** (⚙ Settings): open Zcopier, show a notification (default) or do nothing.
  Jobs that start together give one notification; jobs added while a copy is running give none.
- **When the copy finishes** (⚙ Settings): open Zcopier, show a notification or do nothing;
  when some files could not be transferred it always opens Zcopier or shows a notification.
- **Updates**: at startup (option, on by default) and from ⚙ Settings → **Check for updates**,
  Zcopier checks the GitHub releases; when a newer version exists a banner offers to install it:
  it downloads the installer, closes Zcopier and starts it.

## File Explorer integration

The direct entries ("… with Zcopier") start the job immediately, even if another one is running.
The **Zcopier** submenu has the same actions **at the end of the queue** (they wait their turn)
or **at the top of the queue** (they start as soon as a slot is free), for both copy and move.

| Where | Entries |
| --- | --- |
| Right-click on files, folders, drives | **Copy with Zcopier…**, **Move with Zcopier…** (pick the destination), **Zcopier** submenu with your presets, end/top of queue variants and **Manage presets…** |
| Right-click on a folder after Ctrl+C or Ctrl+X | in the **Zcopier** submenu: paste into it (now, end, top) |
| Right-click on a folder background after Ctrl+C or Ctrl+X | **Paste with Zcopier**, **Zcopier** submenu with paste at end / top of queue (moves after Ctrl+X) |
| **Right-button** drag, on drop | **Copy here with Zcopier**, **Move here with Zcopier**, submenus **Zcopier, end of queue** and **Zcopier, top of queue** |

**Instead of Windows** (⚙ Settings → File Explorer → *Use Zcopier instead of Windows*):
normal left-button drag and Ctrl+V go through Zcopier, with Explorer's rules
(same drive = move, other drive = copy, Ctrl forces copy, Shift forces move).
Alt (link) and drags from non-file locations stay with Windows.

The extension is registered for the current user only (HKCU), without admin rights,
and never copies inside Explorer: it hands the work to `zcopier.exe`, which adds it to the
queue of the running instance. On Windows 11 the entries are in the classic menu, under
**Show more options**.

## Install

Download the installer from the [latest release](https://github.com/andreaimpact/zcopier/releases/latest)
(`Zcopier_<version>_x64-setup.exe`, per-user, registers the Explorer extension) or the portable zip
(`zcopier.exe`, `zcopier_shell.dll` and `install.ps1` / `uninstall.ps1` to turn the integration on or off).
The integration can also be toggled from the app: ⚙ Settings → File Explorer.

Every push also builds Zcopier on GitHub Actions (Windows) and uploads the same two packages as artifacts.

Command line:

```text
zcopier.exe copy [--conflict ask|rename|skip|overwrite|overwrite-if-newer] [--top|--now] <sources...> <destination>
zcopier.exe move [--ask-dest] [--top|--now] <sources...>
zcopier.exe --minimized          (start minimized, used by "start with Windows")
zcopier.exe --job <file.zcj>
```

## Repository layout

```text
crates/zcopier_protocol  what the app and the DLL tell each other: registry settings, presets, job file, language
crates/zcopier_core      copy engine (on top of BetterCopy), job queue
crates/zcopier_shell     COM DLL for File Explorer (IShellExtInit + IContextMenu)
app/                     Tauri 2 app: queue window (app/ui) and backend (app/src-tauri)
```

Build on Windows (needs stable Rust and the Visual Studio C++ Build Tools):

```powershell
cargo test --workspace
cargo build --release --workspace   # target\release\zcopier.exe and zcopier_shell.dll
```

## Keeping up with BetterCopy

The disk profiler and the file walker come straight from BetterCopy as a Cargo dependency
pinned to a commit; the copy engine itself is Zcopier's own version (pause, conflict rules, queue).
A daily workflow checks BetterCopy and, when the engine changed, opens an update pull request
with the list of changes and runs the Windows CI on it. Merging it publishes a new patch release,
which installed apps find with **Check for updates**. Details in [UPSTREAM.md](UPSTREAM.md).

## Versioning and releases

Zcopier follows [Semantic Versioning](https://semver.org/) and keeps a [changelog](CHANGELOG.md).
See [RELEASING.md](RELEASING.md) for the policy and how a release is published.

## Notes

- To update or delete `zcopier_shell.dll` after it has been used, restart Explorer:
  Windows keeps it loaded as long as the process is alive.
- Entries in the modern Windows 11 menu (not only under "Show more options") need a signed
  MSIX package and are planned for a later version.

## License

MIT. The engine derives from BetterCopy, © BetterCopy Contributors, MIT (see `LICENSE-BetterCopy`).
