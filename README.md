# ferrixd plugins

The official plugin catalog of [ferrixd](https://github.com/ferrixd/ferrixd),
and the plugins the project maintains.

- **[CATALOG.md](CATALOG.md)**: every listed plugin, official and community,
  with its grants, its settings and an example configuration
- **[Add your plugin](catalog/README.md)**: one TOML file and a pull request
- **[Develop a plugin](https://ferrixd.github.io/ferrixd/guide/plugin-development)**:
  the guide, with a project template and the SDK. The plugins here use it, too.

## The plugins

| Module | What it does | Grants |
| --- | --- | --- |
| [`10-antiflood`](CATALOG.md#antiflood) | Blocks floods, repeated messages, mass mentions and floods of reactions, warns once, kicks who goes on, and bans them for a while if you like | `send_notice`, `kick`, `mode` |
| [`15-raidguard`](CATALOG.md#raidguard) | Closes a channel to people without an account while many of them rush in, and opens it again. `/lockdown` and `/unlock` for operators | `mode`, `send_notice`, `bot` |
| [`20-linkguard`](CATALOG.md#linkguard) | Links only from people with an account; allowed domains are open to everyone, blocked ones to nobody, with their subdomains | none |
| [`30-greeter`](CATALOG.md#greeter) | A notice at the first visit, once per account or nick, or once per channel with its own words. Only checksums are stored | `send_notice` |
| [`40-karma`](CATALOG.md#karma) | `nick++ for a reason` and `nick--` for people who are there, not for oneself, with a waiting time. `!karma [nick\|top\|bottom]` | `send_message`, `bot` |
| [`45-faq`](CATALOG.md#faq) | `!rules` and the like: short texts that editors write in the chat | `send_message`, `bot` |
| [`47-remind`](CATALOG.md#remind) | `!remind 1h30m <text>`, or `/remind` for oneself alone. Survives restarts | `send_message`, `bot` |
| [`48-poll`](CATALOG.md#poll) | `!poll Question? \| Yes \| No` with a time limit, `!vote 1`, or `/vote` unseen by others | `send_message`, `bot` |
| [`50-seen`](CATALOG.md#seen) | `!seen <nick>` tells when, how and where, never what was said. Quiet about `+s` and `+p` channels, those in `hide_channels`, and people who said `!seen off` | `send_message`, `bot` |
| [`60-chanbot`](CATALOG.md#chanbot) | A bot keeps channels open that ferrixd would remove when empty, and comes back when it is missing. Gives `+o` to accounts, at the join, the login or with `/op`, and restores `+I` masks after a restart. Only trusted accounts, operators and bots change topic, modes and `+o` or rename a channel, and only they and the bot create one | `bot`, `mode` |
| [`70-matrix-bridge`](CATALOG.md#matrix-bridge) | Connects channels with Matrix rooms, in both directions, through an account that you make for it. `/matrix` tells which room it is | `http`, `bot` |

They need ferrixd 1.17.0 or newer (plugin ABI 6).

They speak English; `language = "de"` makes them speak German, and
`text_<key>` replaces a single text. The catalog lists the keys of each plugin.

## Installing

1. Download `<module>.wasm` and `<module>.plugin.toml` from the
   [latest release](https://github.com/ferrixd/ferrixd-plugins/releases/latest)
   into the folder that `[plugins] dir` names in `ferrixd.toml`. The manifest
   holds the checksum of the module; ferrixd refuses one that does not match.
2. Copy the example configuration from the [catalog](CATALOG.md) and adapt it.
3. Restart ferrixd. It loads plugins only when it starts.
4. `ferrixd ctl plugins` shows calls, blocked messages and crashes (*traps*) of
   each plugin.

```sh
gh attestation verify 20-linkguard.wasm --repo ferrixd/ferrixd-plugins   # built here?
```

**Order.** Plugins run in the order of their file names, hence the numbers. If
you rename a module, use the new name in the manifest and in `[plugins.*]`.

**Bots and commands.** With a bot in `[plugins.bots]`, `raidguard`, `karma`,
`faq`, `remind`, `poll`, `seen`, `chanbot` and `matrix-bridge` offer
[commands](https://ferrixd.github.io/ferrixd/guide/bot-commands) that clients
such as the web client complete and check, and answer in private if one likes.
Each plugin needs its own bot. All but `chanbot` and `matrix-bridge` work without
one, too: then the server answers the `!` commands. The grant `bot` is needed either way.

**Matrix.** `matrix-bridge` needs an account on a homeserver:

1. Make one for it, such as `@irc:example.org`, and invite it to the rooms. Do
   not use your own: the bridge ignores what its account writes.
2. Get an access token for it. With a password, this prints one:

   ```sh
   curl -d '{"type": "m.login.password", "password": "…",
     "identifier": {"type": "m.id.user", "user": "irc"}}' \
     https://matrix.example.org/_matrix/client/v3/login
   ```

3. Put the token into the environment of ferrixd (`MATRIX_TOKEN`), the host of
   the homeserver into `[plugins.http]`, and the channels with their rooms into
   `rooms`. If something does not work, the log says what.

Whoever has the token can read and write as this account. Use `https://`, unless
the homeserver is on the same machine.

**Several servers.** Run plugins that answer in channels (`karma`, `faq`,
`remind`, `poll`, `seen`) and `matrix-bridge` on one server of a network only, or
each of them answers or sends. `antiflood`, `raidguard`, `linkguard` and `greeter` look after the
people of their own server and belong on every one.

**Answers.** `karma`, `faq`, `remind`, `poll` and `seen` answer `!` commands at
the next timer tick, so they need
`[plugins] tick_secs = 1`, like `matrix-bridge`. ferrixd carries out what a plugin wants before it
delivers the message that led to it: an immediate answer would stand above the
question.

**Taking grants away** works without a restart: remove them from
`[plugins.grants]` and `REHASH`, or use
`ferrixd ctl plugin revoke <plugin> <grant>`. To remove a plugin, delete its two
files and restart.

**State.** What a plugin stores is in `<plugin>.kv` in `[plugins] state_dir`,
one entry per line, in Base64. Change it only while ferrixd is stopped: plugins
keep it in memory as well.

## Building

```sh
./build.sh                              # in a Rust container, into dist/
OUT=/etc/ferrixd/plugins ./build.sh     # the same, into the server's folder
```

or without Docker:

```sh
rustup target add wasm32-unknown-unknown
cargo build --release --workspace --target wasm32-unknown-unknown
python3 scripts/package.py              # modules, manifests, SHA256SUMS in dist/
```

Before a pull request:

```sh
cargo fmt --all && cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
python3 scripts/catalog.py --write && python3 scripts/test_catalog.py
python3 scripts/smoke.py --binary /path/to/ferrixd   # all plugins in a real server
```

Each plugin is a crate in `crates/`. `crates/common` holds what they share on top
of the SDK: settings, texts in two languages, bot commands and delayed answers.
Names, grants and manifests come from `catalog/*.toml`.

## Versions and releases

All plugins have one version, which counts for the repository: they are built,
tested and released together. A release can therefore contain plugins that did
not change; the [changelog](CHANGELOG.md) says which did.

To release, set the version in `Cargo.toml` and in the catalog entries, run
`cargo check` and `scripts/catalog.py --write`, date the section in the
changelog, and publish a GitHub Release with the tag `vX.Y.Z` on `main`. The
[workflow](.github/workflows/release.yml) builds and attests the files and
attaches them.
