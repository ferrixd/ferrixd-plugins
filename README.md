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
| [`10-antiflood`](CATALOG.md#antiflood) | Blocks floods and repeated messages, warns once, kicks who goes on. Operators and bots are exempt | `send_notice`, `kick` |
| [`20-linkguard`](CATALOG.md#linkguard) | Links only from people with an account; allowed domains are open to everyone, with their subdomains | none |
| [`30-greeter`](CATALOG.md#greeter) | A notice at the first visit, once per account or nick. Only checksums are stored | `send_notice` |
| [`40-karma`](CATALOG.md#karma) | `nick++` and `nick--` for people who are there, not for oneself, with a waiting time. `!karma [nick\|top]` | `send_message` |
| [`50-seen`](CATALOG.md#seen) | `!seen <nick>` tells when, how and where, never what was said. Quiet about `+s` and `+p` channels and those in `hide_channels` | `send_message` |
| [`60-chanbot`](CATALOG.md#chanbot) | A bot keeps channels open that ferrixd would remove when empty, and comes back when it is missing. Gives `+o` to accounts and restores `+I` masks after a restart. Only trusted accounts, operators and bots change topic, modes and `+o` or rename a channel, and only they and the bot create one | `bot`, `mode` |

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

**Answers.** `karma` and `seen` answer at the next timer tick, so they need
`[plugins] tick_secs = 1`. ferrixd carries out what a plugin wants before it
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
of the SDK: settings, texts in two languages and delayed answers. Names, grants
and manifests come from `catalog/*.toml`.

## Versions and releases

All plugins have one version, which counts for the repository: they are built,
tested and released together. A release can therefore contain plugins that did
not change; the [changelog](CHANGELOG.md) says which did.

To release, set the version in `Cargo.toml` and in the catalog entries, run
`cargo check` and `scripts/catalog.py --write`, date the section in the
changelog, and publish a GitHub Release with the tag `vX.Y.Z` on `main`. The
[workflow](.github/workflows/release.yml) builds and attests the files and
attaches them.
