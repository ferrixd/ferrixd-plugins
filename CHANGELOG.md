# Changelog

All plugins of this repository share one version. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/).

## [Unreleased]

## [3.1.0] — 2026-12-30

### Added

- **matrix-bridge**: connects channels with Matrix rooms, in both directions, with
  names, `/me`, formatting, edits and several lines. It needs an account on a
  homeserver, and the grants `http` and `bot`. `/matrix` tells which room it is.

### Changed

- All plugins are built with version 1.4 of the SDK, which takes fewer
  instructions for what the bots say and for HTTP requests. Otherwise, the
  other plugins did not change.

## [3.0.0] — 2026-12-29

Four new plugins, commands that clients complete, and more to set in all the
others. The plugins are for plugin ABI 6 and **need ferrixd 1.17.0 or newer**.

### Upgrading from 2.0.0

1. Update ferrixd to 1.17.0 first: older servers refuse to load these plugins.
   On ferrixd 1.4.0 to 1.16, stay with 2.0.0.
2. Add the new grants, or ferrixd refuses the plugins:

   ```toml
   [plugins.grants]
   "10-antiflood" = ["send_notice", "kick", "mode"]
   "40-karma" = ["send_message", "bot"]
   "50-seen" = ["send_message", "bot"]
   ```

3. For the commands, give the plugins a bot (`[plugins.bots]`, see the
   [catalog](CATALOG.md)). Without one, `!karma` and `!seen` work as before.
4. `antiflood` now also stops messages that name more than 8 people of the
   channel, and more than 12 reactions in 8 seconds. `max_mentions = "0"` and
   `max_reactions = "0"` turn that off.
5. `linkguard` now checks topics as well.

What the plugins stored is kept. `greeter` and `karma` write it in a new form:
to go back to 2.0.0, restore their `.kv` files from before.

### Added

- **raidguard**: closes a channel to people without an account while many of them
  rush in, with `+M` for those who are in already, and opens it again.
  Operators have `/lockdown` and `/unlock`.
- **faq**: `!rules` and the like show texts that editors write with `!faq set`.
- **remind**: `!remind 1h30m <text>` in the channel, `/remind` in private.
  Reminders survive a restart, and private ones wait for the next login.
- **poll**: `!poll Question? | Yes | No` with a time limit and one vote per
  person, also if they change their nick. `/vote` votes unseen by others.
- Bot commands (ABI 6), with descriptions in English and German: `/karma`,
  `/karma-list`, `/seen`, `/seen-privacy`, `/op`, `/deop`, `/chanbot` and those
  of the new plugins. A plugin with a bot speaks as that bot.
- **antiflood**: `max_mentions`, `max_reactions`, `ban_minutes` for a ban that
  ends by itself, `exempt_accounts` and `exempt_channels`.
- **linkguard**: `block_domains` for everybody. Private messages are checked if
  the server shows them to plugins.
- **greeter**: `message #channel`, greetings of several lines, `{topic}`, and
  `per_channel`. Who was greeted as a guest and logs in is not greeted again.
- **karma**: remembers the reason in `nick++ for …` (public channels only),
  `!karma bottom`, `channels`, `minus` and `announce`.
- **seen**: `!seen off` deletes what is stored about somebody and stores nothing
  more, `!seen on` takes that back. `forget_days` deletes old sightings.
- **chanbot**: gives `+o` also to who logs in while being in the channel,
  `auto_op`, and looks after its channels as soon as the bot is back.

### Changed

- The manifests of all plugins name ABI 6 instead of 3 or 4.
- The catalog accepts plugins for plugin ABI 6 (ferrixd 1.17.0). `abi` in an
  entry is the ABI a plugin was written for, no longer the lowest it could run
  with.
- `karma` and `seen` no longer react to what bots say.
- `greeter` remembers up to 1800 people instead of 900.

### Fixed

- With a full store, `karma`, `greeter` and `seen` could need more instructions
  than ferrixd allows by default, and then did nothing.
- `chanbot` did not find its bot if that had to take another nick, and tried to
  bring it in again and again.
- `linkguard` reads the names in links as browsers do: `%61ds.example.com` and
  `ａｄｓ.example.com` are `ads.example.com`. Domains with other letters can be
  listed as they are or as `xn--…`.
- `chanbot` gave `+o` to a nick even if its owner had logged out or somebody
  else had it by then.
- In channels with more than 512 people, `chanbot` could miss its bot and those
  who get `+o`, and `karma` ignored votes for some of them.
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

[Unreleased]: https://github.com/ferrixd/ferrixd-plugins/compare/v3.1.0...HEAD
[3.1.0]: https://github.com/ferrixd/ferrixd-plugins/compare/v3.0.0...v3.1.0
[3.0.0]: https://github.com/ferrixd/ferrixd-plugins/compare/v2.0.0...v3.0.0
[2.0.0]: https://github.com/ferrixd/ferrixd-plugins/releases/tag/v2.0.0
