# Changelog

All plugins of this repository share one version. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/).

## [Unreleased]

This will be 2.0.0, the first release with files to download.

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
- The README is in English (#7).

### Fixed

- linkguard missed links behind other characters or in formatted text, and read
  the host differently from browsers when there was a backslash (#2).
- seen named a secret channel once it was empty and gone. It no longer stores
  the names of secret and private channels, and names only those that exist.

### Security

- CI checks formatting and lints, all actions are pinned to commits, and
  Dependabot proposes updates (#6).
