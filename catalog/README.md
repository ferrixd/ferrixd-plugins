# The plugin catalog

One TOML file per plugin. The
[catalog](../CATALOG.md) is made from these files.

## Adding a plugin

1. Copy [`seen.toml`](seen.toml) to `<name>.toml` and fill it in. Set `kind`
   to `community`, add `revision` and `tested`, and leave `module` out.
2. Run `python3 scripts/catalog.py --write` (Python 3.11 or newer). It
   checks the entry and updates `CATALOG.md`.
3. Open a pull request against `main` with both files. Say how you tested the
   plugin.

A plugin is accepted when

- its source is public, under a license that lets others use and change it;
- it builds from the revision named, with the steps in its README;
- `ferrixd plugin inspect` reports no problems, and it was tried on a server
  of the version in `tested`;
- it asks for no more grants than it uses, and its README says what each is
  for;
- the entry says so if the plugin sends anything to other servers, stores what
  people write, or can ban;
- it does what the entry says, and nothing harmful or hidden.

An entry is a listing, not an endorsement or a review of the code. Entries of
plugins that no longer load, have a known security problem or lost their
source are removed. To report one, open an issue; for a security problem,
follow ferrixd's
[security policy](https://github.com/ferrixd/ferrixd/blob/main/SECURITY.md).

To update an entry, change `version`, `revision` and `tested` together.

## Fields

| Field | | |
| --- | --- | --- |
| `name` | required | lower case, digits and `-`; also the file name. Prefix a common word with yours: `example-greeter` |
| `summary` | required | what it does, in one line, without a full stop |
| `kind` | required | `community`; `official` is for the plugins of this repository and the examples of ferrixd |
| `version` | required | the plugin's version |
| `license` | required | SPDX expression |
| `maintainer` | required | who answers for it: a person, project or GitHub name |
| `source` | required | `https://` address of the source |
| `revision` | community | the commit ID or version tag this entry describes; not a branch |
| `abi` | required | the plugin ABI it was written for, the same as in its manifest. A server with a lower one refuses to load it. Not lower than what `ferrixd plugin inspect` shows (*uses*) |
| `ferrixd` | required | the oldest ferrixd version it works with |
| `tested` | community | the ferrixd version it was tried with |
| `capabilities` | required | the grants it needs, `[]` for none |
| `module` | official | the file name of the module in a release, without `.wasm`; plugins run in the order of these names |
| `language` | optional | the language of its messages, if not English |
| `description` | required | a few sentences: what one has to know before installing it |
| `config` | required | the `[plugins…]` tables an operator needs, as a working example |
| `settings` | optional | what each key of `[plugins.config.<name>]` means |

## Official plugins

The ferrixd project maintains them. They live in [`crates/`](../crates) and
have unit tests. `scripts/package.py` makes their manifests from the entries
here, and `scripts/smoke.py` starts them all in the latest ferrixd release. The
examples in the
[ferrixd repository](https://github.com/ferrixd/ferrixd/tree/main/examples/plugins)
are listed too; ferrixd's own CI tests what those do.

When a release of ferrixd brings a new plugin ABI, copy its
[`plugin-abi.json`](https://ferrixd.github.io/ferrixd/plugin-abi.json) here, and
raise `abi` and `ferrixd` of the plugins in this repository to it.
