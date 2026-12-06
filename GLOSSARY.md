# Glossary

The words the code and the docs use for Zcopier's domain. When a name in the
code and a word here disagree, one of them is wrong: fix it, or fix this file.

**Job**: one transfer, a copy or a move, of some sources into one destination
folder. A request with several destinations becomes one job per destination.

**Queue**: the ordered list of jobs and the scheduler that starts them, one
at a time by default (`max_parallel`), or one per disk when parallel-by-disk is on.

**Job status**: where a job is in its life (`JobStatus`).
- *Queued*: waiting for its turn.
- *Held*: waiting, but set aside by the user; the scheduler skips it until it is resumed.
- *Running*: being copied.
- *Paused*: started, then paused by the user.
- *Done*: finished with every file transferred.
- *Failed*: finished, with at least one file not transferred.
- *Cancelled*: stopped by the user.

**Held vs Paused**: *Held* is for a job that has not started, *Paused* for one
that has. The user sees "Hold" and "Pause" on the same button.

**Unfinished**: queued, held, running or paused. This is what the window and the tray
count as "jobs to complete".

**Busy**: queued, running or paused. This is work that will finish without the user doing anything.
A held job is unfinished but not busy. When only held jobs are left, the
queue says it has finished.

**Current job**: the job the compact view and the tray are about: the first
running one, else the first paused one.

**Job action**: something the user can do to one job (`JobAction`): pause,
hold, resume, retry, cancel, remove, move, move-file, conflict, rename, open.
Which actions a status allows is decided only by `JobStatus::actions`. The
snapshot carries them to the UI, and the queue refuses any other.

**Snapshot**: `QueueView`, the queue as the window, the tray, the taskbar
thumbnail and the notifications see it. It holds every job's view (`JobView`) with its
title and allowed actions, plus the counts per status and the current job.

**Title**: the name a job is shown under. It is the user's name for it, else
the preset's name, else its first source and how many more ("photos and 3
more"). The *default title* is what clearing the user's name gives back.

**Preset**: a saved destination with a kind (copy or move) and a position,
shown in File Explorer's menu. The menu sees a *menu preset*: the line the app
writes to the registry for each visible preset.

**Position**: where a new job enters the queue. *End*, *Top* (runs next) or *Now*
(starts even if no slot is free).

**Conflict policy**: what to do when a file already exists at the destination.
The choices are Ask, Keep both, Skip, Replace or Replace if newer.

**Job file**: the small text file (`.zcj`) through which the shell extension hands a job to
the app.

**Protocol**: everything the app and the shell extension tell each other. It covers
the settings under `HKCU\Software\Zcopier` (Language, Presets, DefaultHandler),
the menu preset line, the job file and the language rule. It is defined once, in
`zcopier_protocol`, and both sides use it.

**Finish action**: what happens when the copy starts or finishes: open
Zcopier, show a notification, or nothing.
