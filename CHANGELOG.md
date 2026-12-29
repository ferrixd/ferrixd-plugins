# Changelog

All plugins of this repository share one version. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/).

## [Unreleased]

## [2.0.1] — 2026-12-29

For ferrixd 1.17.0 and its plugin ABI 6. The plugins behave as in 2.0.0, need
no new setting and still run on ferrixd 1.4.0 or newer.

### Changed

- The catalog accepts plugins for plugin ABI 6 (ferrixd 1.17.0). The plugins
  here do not need it.

### Fixed

- The catalog check took the newest function of a capability for its age. With
  ABI 6 it would have asked every plugin with a bot for ferrixd 1.17.0.

## [2.0.0] — 2026-12-24

The first release with files to download. The plugins need ferrixd 1.4.0 or
newer.

### Upgrading from 1.0.0

The defaults no longer belong to one network. To keep what you had, set:

| Plugin | Setting |
| --- | --- |
| all | `language = "de"`: the texts are English by default |
| `20-linkguard` | `allow_domains`: none by default |
| `30-greeter` | `channels`: all by default |
| `50-seen` | `hide_channels`: none by default, besides secret and private ones |

`build.sh` writes to `dist/`; `OUT=/opt/ferrixd/plugins ./build.sh` writes to
where it did before. It needs Python 3.11. Stored data stays valid.

### Added

- Releases with modules, manifests, `SHA256SUMS` and attestations, and links to
  them in the catalog (#4).
- `language` and `text_<key>` for every plugin (#3).
- linkguard: `bare_domains` says which addresses without `https://` count (#2).

### Changed

- No default names a real domain or channel (#3).
- The plugins use the published SDK `ferrixd-plugin` (#5).
- The manifests name the lowest ABI a plugin works with.
- The catalog accepts plugins for plugin ABI 5 (ferrixd 1.16.0). The plugins
  here do not need it.
- The README is in English (#7).

### Fixed

- linkguard missed links behind other characters or in formatted text, and read
  the host differently from browsers when there was a backslash (#2).
- seen named a secret channel once it was empty and gone. It no longer stores
  the names of secret and private channels, and names only those that exist.
- chanbot set `+I` masks that did not fit into one timer tick only after the
  next `check_secs`. Now they follow at the next tick.

### Security

- CI checks formatting and lints, all actions are pinned to commits, and
  Dependabot proposes updates (#6).

[Unreleased]: https://github.com/ferrixd/ferrixd-plugins/compare/v2.0.1...HEAD
[2.0.1]: https://github.com/ferrixd/ferrixd-plugins/compare/v2.0.0...v2.0.1
[2.0.0]: https://github.com/ferrixd/ferrixd-plugins/releases/tag/v2.0.0
