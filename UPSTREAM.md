# Keeping up with BetterCopy

Zcopier uses the engine of [BetterCopy](https://github.com/articulite/BetterCopy) (MIT) and follows
it as it is updated.

## What comes from BetterCopy, and how

| Upstream | In Zcopier | How it arrives |
| --- | --- | --- |
| `better_copy_core/src/profiler.rs` (drive type, concurrency) | `zcopier_core::profiler` | Cargo dependency, **used as is** |
| `better_copy_core/src/walker.rs` (file list, long paths, self-copy checks) | `zcopier_core::walker` | Cargo dependency, **used as is** |
| `better_copy_core/src/engine.rs` (parallel copy) | `crates/zcopier_core/src/engine.rs` | **rewritten** (pause, conflict rules, queue, per-file progress): upstream changes are ported by hand |
| `better_copy_core/src/trigger.rs`, GUI, `bcopy` | not used | Zcopier integrates with Explorer through its own COM DLL |

The BetterCopy revision is pinned in one place, `crates/zcopier_core/Cargo.toml`:

```toml
better_copy_core = { git = "https://github.com/articulite/BetterCopy", rev = "<commit>" }
```

## Automatic updates

The [`bettercopy-sync.yml`](.github/workflows/bettercopy-sync.yml) workflow runs every day
(and by hand from *Actions → BetterCopy sync → Run workflow*, optionally towards a given ref):

1. it checks for new upstream commits in `better_copy_core/` (commits touching only README or benchmarks don't count);
2. if there are some, it bumps the revision, `Cargo.lock` and the changelog, and opens (or updates) a pull request
   from the `bettercopy/update` branch, assigned to the repository owner with a review request so GitHub notifies them.
   The pull request lists the commits and changed files and, when `engine.rs` changed, includes its diff and the
   `engine-port-needed` label. It is labelled `release:patch`;
3. it starts the Windows CI on that branch: build, engine tests on NTFS, COM test of the DLL, installer.

With green CI and no `engine-port-needed`, the pull request can be merged as is. With `engine-port-needed`,
port the upstream changes Zcopier needs into its `engine.rs` first (the diff is in the pull request description),
or write in the pull request why they are not needed.

Merging publishes a new patch release (see [RELEASING.md](RELEASING.md)), which installed apps offer with
**Check for updates**.

The same check runs locally with `scripts/bettercopy-sync.sh [ref]`.

### Repository setting

For the workflow to open pull requests, enable **Allow GitHub Actions to create and approve pull requests**
in *Settings → Actions → General → Workflow permissions*.
