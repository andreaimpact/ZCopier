# Changelog

All notable changes to Zcopier are listed here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/) with one line per change, and versions
follow [Semantic Versioning](https://semver.org/). See [RELEASING.md](RELEASING.md).

## [Unreleased]

- Added: presets (Settings → Presets): saved copy or move jobs with a destination folder (Browse…), a position in the queue (no queue, end, top) and optionally their own rule for existing files; they appear at the top of the Zcopier submenu when right-clicking files in File Explorer, with "Manage presets..." to open them in Settings (#11).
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

