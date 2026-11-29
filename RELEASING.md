# Versioning and releases

## Version numbers

Zcopier uses [Semantic Versioning](https://semver.org/): `MAJOR.MINOR.PATCH`, tagged `vMAJOR.MINOR.PATCH`.
The version lives in two places that always match: `version` in `[workspace.package]` of the root
`Cargo.toml` and `version` in `app/src-tauri/tauri.conf.json`. Only the release workflow changes them.

What each part means:

| Bump | When | Examples |
| --- | --- | --- |
| **MAJOR** | Something users or scripts relied on stops working | command line options removed or changed, `.zcj` job files or `settings.json` no longer read, a Windows version dropped |
| **MINOR** | New features or visible behaviour changes, backwards compatible | new queue or Explorer actions, new settings, engine changes ported from BetterCopy that change how copies behave |
| **PATCH** | Fixes and maintenance with no new behaviour | bug fixes, BetterCopy engine updates that only bump the pinned revision, dependency updates, translations |

While the version is `0.x`, Zcopier is pre-1.0: a breaking change bumps MINOR instead of MAJOR.
`1.0.0` is released once the Explorer integration and the job file format are considered stable.

## Changelog

[`CHANGELOG.md`](CHANGELOG.md) has an `## [Unreleased]` section at the top. Every pull request that
changes what users get adds one line there, starting with `Added:`, `Changed:`, `Fixed:` or `Removed:`.
The BetterCopy update pull requests add their line automatically.

At release time the workflow turns `[Unreleased]` into `## [X.Y.Z] - date` and uses its lines
as the release notes.

## Publishing a release

Releases are built and published by [`.github/workflows/release.yml`](.github/workflows/release.yml).
It writes the new version into the project, runs the tests, builds the app and the installer,
commits `Release X.Y.Z` to `main`, tags `vX.Y.Z`, and publishes a GitHub release with
`Zcopier_X.Y.Z_x64-setup.exe` and `Zcopier-portable-X.Y.Z.zip`. Installed apps find it with
**Check for updates**.

There are two ways to start it:

- **Label a pull request** `release:patch`, `release:minor` or `release:major` before merging it:
  the release starts when it is merged into `main`. BetterCopy update pull requests get
  `release:patch` automatically; change it to `release:minor` when the update brings new behaviour,
  or remove it to merge without releasing.
- **By hand**: *Actions → Release → Run workflow*, choosing `patch`, `minor` or `major`.

If the current version has never been released (no `vX.Y.Z` tag yet), the workflow publishes
it as is instead of bumping: that is how the first release, `0.1.0`, is made.
