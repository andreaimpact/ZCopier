# Changelog

All notable changes to Zcopier are listed here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/) with one line per change, and versions
follow [Semantic Versioning](https://semver.org/). See [RELEASING.md](RELEASING.md).

## [Unreleased]

## [0.6.3] - 2026-12-06

- Changed: "Check for updates" looks for releases at the repository's new address (Impact-Spa/ZCopier) and still accepts installers from the old one (andreaimpact/zcopier), so updates keep working after the repository moves.

## [0.6.2] - 2026-12-06

- Changed: the app and the File Explorer extension share one definition of what they tell each other (registry settings, presets, job file, language); the app no longer runs `reg.exe` for its own settings.
- Changed: errors in a job file are shown in the interface language.

## [0.6.1] - 2026-12-06

- Fixed: a job without a name had a different name in the notifications ("photos and 3") than in the window ("photos and 3 more"); both now use the window's.
- Changed: the tray tooltip counts held jobs among the jobs still in the queue, as the window does.
- Changed: the queue decides in one place what can be done with a job in each state (pause, hold, resume, retry, cancel, remove, move, change the conflict rule, open), and the window, the compact view and the app's commands all follow it.

## [0.6.0] - 2026-12-05

- Changed: in the compact view the top bar shows the whole queue and the bottom bar the file being copied; the job's progress stays as text.
- Added: the queue lists the files still waiting in each running job (the next 100), and the items picked for jobs that haven't started; in the full view under "N files waiting", in the compact view by opening a job, each job in its own box.
- Added: arrows next to each waiting file move it up or down; the engine now takes files in the queue's order, so a file moved up is copied sooner.
- Added: Settings → Whole-queue bar: speed graph or a plain thick bar.
- Added: rename a job from the queue (double-click its name or use the pencil, in the full and the compact view); the name is shown everywhere the job is, including the notifications; an empty name puts back the default one, and jobs started from a preset are named after it.
- Added: Settings → When the copy starts: open Zcopier, show a notification (default) or do nothing. Jobs coming from File Explorer no longer bring the window up by themselves.
- Fixed: in the compact view the queue list could not be opened when only one job was running; it now always shows, opens and closes with its header, and the window resizes after the list has been laid out.

## [0.5.0] - 2026-12-04

- Fixed: in the "The file already exists" dialog, pressing Enter cancelled the whole job; focus now starts on Keep both, Enter no longer submits from the checkbox, and "Cancel the job…" sits apart and asks first.
- Changed: the conflict dialog makes Keep both the main choice instead of Replace, shows exact byte sizes when the rounded sizes look the same, and for a move explains what Skip, Replace and Keep both do to the original.
- Added: the New job dialog explains, when Move is selected, that originals are deleted only at the end after each copied file is checked; move jobs are labelled in the warning colour.
- Added: cancelling or removing a job that has started asks first and says what happens to the files already copied (and, for a move, that nothing is deleted from the source).
- Changed: time left is shown in large type on each running job's title line and next to the whole-queue percentage.
- Changed: queued jobs take a single line; their buttons appear on hover or keyboard focus.
- Changed: a job where only some files failed keeps a done-coloured bar (the red "With errors" label stays); finished jobs show files and size copied and an "Open folder" button.
- Changed: toolbar buttons have icons; in a narrow window they show icons only, so the header stays on one row. "Pause queue" is disabled when nothing is waiting.
- Changed: the same choices have the same names everywhere: Replace, Replace if newer, Keep both, Skip, Ask me for existing files; Start now, Top of queue, End of queue for the position.
- Changed: one set of drawn icons replaces the ▲ ▼ ✕ ⚙ characters and the emoji in the presets list.
- Changed: light and dark themes share the same type and shapes (no uppercase titles, bold buttons or glow only in dark); the logo is mint in both; text uses four sizes.
- Changed: the light theme's accent moves to a deep mint of the same hue as the dark theme's mint, and the speed graph and selection use the mint family in both themes.
- Fixed: once the queue is done, a job with errors is no longer hidden behind "All jobs have finished": the full view and the compact view say how many jobs had errors, and the compact view keeps failed jobs listed with Retry.

## [0.4.0] - 2026-12-04

- Added: presets (Settings → Presets): saved copy or move jobs with a destination folder (Browse…), and a position in the queue (no queue, end, top); they appear at the top of the Zcopier submenu when right-clicking files in File Explorer, with "Manage presets..." to open them in Settings (#11).
- Added: icons next to Zcopier's entries in the File Explorer menus (copy, move, Zcopier submenu, queue position of each preset, settings).

## [0.3.0] - 2026-12-03

- Added: Settings → "When the copy finishes": when the queue has finished its work Zcopier shows a notification (default), opens its window or does nothing; when some files could not be transferred it opens the window (default) or shows a notification, never nothing (#9).

## [0.2.0] - 2026-12-02

- Added: speed graph behind the progress bars (whole queue and running jobs in the full view, current job in the compact view), plotted against the bytes copied so it lines up with the bar; Settings → "Show the transfer speed as a graph behind the progress bars" turns it off (on by default).
- Added: Settings → "Start in compact view" opens Zcopier in the compact view at every start (including from the File Explorer menu, drag and drop and Windows startup); off by default, the window keeps opening in the view used last.
- Fixed: with "Use Zcopier instead of Windows" on, a plain drag and drop (and Ctrl+V) in Explorer still used the Windows copy; Zcopier's item is now the default of the drag and drop menu Explorer builds for a plain drop.

## [0.1.1] - 2026-11-29

- Added: dark theme with a mint accent; Settings → Theme picks Automatic (follows Windows), Light or Dark.

## [0.1.0] - 2026-11-29

- Added: editable job queue (reorder, pause and resume, hold, cancel, retry) with a whole-queue progress bar.
- Added: File Explorer right-click menu and right-button drag and drop, with an option to replace Windows copy and move.
- Added: conflict handling (ask, keep both, skip, overwrite, overwrite if newer), multiple destinations, parallel disks option.
- Added: compact view, notification area icon, start with Windows, taskbar progress and speed chart.
- Added: "Check for updates": looks for new GitHub releases at startup and installs them.
- Added: English interface; Italian follows the Windows display language or Settings → Language. The Explorer menu entries follow the same setting.
- Changed: the disk profiler and file walker now come directly from BetterCopy, pinned to `a3e239b`; a daily workflow proposes engine updates.

