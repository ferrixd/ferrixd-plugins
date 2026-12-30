# Plugin catalog

Plugins for [ferrixd](https://github.com/ferrixd/ferrixd).
[Installing a plugin](https://ferrixd.github.io/ferrixd/reference/plugin-catalog#installing-a-plugin)
explains the steps. The plugins of this repository are ready to download, or
to [build](README.md#building) yourself.

- **Official** plugins are maintained by the ferrixd project and tested by CI.
- **Community** plugins are everything else, wherever they are hosted. Their
  maintainers answer for them. An entry means that somebody showed the plugin
  to work with the ferrixd version named; it is **not a security review**.

A plugin can only do what you grant it, but what you grant it, it can do. Read
the source before you give it `kline`, `gline`, `mode` or `http`, and note that
every plugin sees the channel messages of your server.

To list your plugin, see [catalog/README.md](catalog/README.md).

<!-- catalog:begin (scripts/catalog.py --write) -->

## Official plugins

| Plugin | What it does | ABI | ferrixd | Grants |
| --- | --- | --- | --- | --- |
| [antiflood](#antiflood) | Slows down floods, repeated messages and mass mentions, kicks or bans repeat offenders | 6 | ≥ 1.17.0 | `send_notice`, `kick`, `mode` |
| [chanbot](#chanbot) | Keeps channels open with a bot, gives accounts operator status, protects topic and modes | 6 | ≥ 1.17.0 | `bot`, `mode` |
| [example-greeter](#example-greeter) | Welcomes people who join a channel for the first time | 3 | ≥ 1.4.0 | `send_notice` |
| [faq](#faq) | Answers !rules and the like with texts that editors write in the chat | 6 | ≥ 1.17.0 | `send_message`, `bot` |
| [greeter](#greeter) | Welcomes newcomers once per account or nick, in each channel with its own words | 6 | ≥ 1.17.0 | `send_notice` |
| [karma](#karma) | Counts nick++ and nick--, remembers what for, answers !karma | 6 | ≥ 1.17.0 | `send_message`, `bot` |
| [linkguard](#linkguard) | Lets only people with an account post links, and closes domains to everybody | 6 | ≥ 1.17.0 | none |
| [llm-assistant](#llm-assistant) | A bot that answers mentions through an OpenAI-compatible chat API | 4 | ≥ 1.4.0 | `bot`, `http` |
| [matrix-bridge](#matrix-bridge) | Connects channels with Matrix rooms, in both directions | 6 | ≥ 1.17.0 | `http`, `bot` |
| [poll](#poll) | Runs polls in a channel, with a time limit and one vote each | 6 | ≥ 1.17.0 | `send_message`, `bot` |
| [raidguard](#raidguard) | Closes a channel to guests while many of them rush in | 6 | ≥ 1.17.0 | `mode`, `send_notice`, `bot` |
| [remind](#remind) | Reminds people of something later, in the channel or in private | 6 | ≥ 1.17.0 | `send_message`, `bot` |
| [seen](#seen) | Answers !seen with when and where somebody was last active | 6 | ≥ 1.17.0 | `send_message`, `bot` |
| [word-filter](#word-filter) | Blocks channel messages that contain listed words | 3 | ≥ 1.4.0 | none |

### antiflood

Slows down floods, repeated messages and mass mentions, kicks or bans repeat offenders. Limits how many messages and reactions a person may send, how often the same message, and how many people one message may mention. Operators and bots are exempt. Bans are off by default and end by themselves.

| | |
| --- | --- |
| Version | 3.1.0 |
| Plugin ABI | 6 |
| ferrixd | 1.17.0 or later |
| Tested with | the latest ferrixd release, by CI |
| Grants | `send_notice`, `kick`, `mode` |
| License | MIT |
| Maintainer | FlauschCode, [source](https://github.com/ferrixd/ferrixd-plugins/tree/main/crates/antiflood) |
| Download | [10-antiflood.wasm](https://github.com/ferrixd/ferrixd-plugins/releases/latest/download/10-antiflood.wasm) and [10-antiflood.plugin.toml](https://github.com/ferrixd/ferrixd-plugins/releases/latest/download/10-antiflood.plugin.toml) |
| Texts in | English, German |

```toml
[plugins.grants]
"10-antiflood" = ["send_notice", "kick", "mode"]

[plugins.config."10-antiflood"]
strikes_to_kick = "0"
```

| Setting | Meaning |
| --- | --- |
| `max_messages` | messages allowed per window (6) |
| `window_secs` | length of that window (8) |
| `repeat_limit` | how often the same text may be sent (3) |
| `repeat_window_secs` | window for repeated texts (60) |
| `strikes_to_kick` | blocked messages until a kick; 0 never kicks (3) |
| `strike_window_secs` | how long a strike counts (300) |
| `ban_minutes` | ban for so long at a kick, by account or host; 0 never bans (0) |
| `max_mentions` | people of the channel that one message may name; 0 is no limit (8) |
| `max_reactions` | reactions allowed per window; 0 is no limit (12) |
| `exempt_accounts` | accounts that the rules do not concern (none) |
| `exempt_channels` | channels without rules (none) |
| `language` | `en` or `de` (en) |
| `text_*` | own words for one text: `rate`, `repeat`, `mentions`, `reactions`, `warning`, `kick` |

### chanbot

Keeps channels open with a bot, gives accounts operator status, protects topic and modes. The bot also needs `[plugins.bots."60-chanbot"]` with a nick, and `[plugins] tick_secs` above 0. Its commands `/op`, `/deop` and `/chanbot` need a client that knows bot commands.

| | |
| --- | --- |
| Version | 3.1.0 |
| Plugin ABI | 6 |
| ferrixd | 1.17.0 or later |
| Tested with | the latest ferrixd release, by CI |
| Grants | `bot`, `mode` |
| License | MIT |
| Maintainer | FlauschCode, [source](https://github.com/ferrixd/ferrixd-plugins/tree/main/crates/chanbot) |
| Download | [60-chanbot.wasm](https://github.com/ferrixd/ferrixd-plugins/releases/latest/download/60-chanbot.wasm) and [60-chanbot.plugin.toml](https://github.com/ferrixd/ferrixd-plugins/releases/latest/download/60-chanbot.plugin.toml) |
| Texts in | English, German |

```toml
[plugins]
tick_secs = 1

[plugins.grants]
"60-chanbot" = ["bot", "mode"]

[plugins.bots."60-chanbot"]
nick = "warden"
channels = ["#lobby"]

[plugins.config."60-chanbot"]
nick = "warden"
channels = "#lobby"
op_accounts = "alice"
```

| Setting | Meaning |
| --- | --- |
| `nick` | the bot's nick |
| `channels` | channels to hold open |
| `op_accounts` | accounts that get +o, and can use `/op` and `/deop` |
| `auto_op` | `no` gives +o only with `/op` (yes) |
| `invex` | invite exceptions to restore, `#ops ~a:account mask; #x mask` |
| `check_secs` | seconds between checks (60) |
| `protect` | protected channels; empty is all of `channels` |
| `trusted_accounts` | accounts that may change topic and modes |
| `language` | `en` or `de` (en) |
| `text_*` | own words for one text: `topic`, `modes`, `ops`, `wait`, `denied`, `absent`, `done`, `failed`, `status`, `bot_there`, `bot_missing`, `protected`, `open` |

### example-greeter

Welcomes people who join a channel for the first time. Shows how a plugin acts with a grant and remembers something. It keeps the last few hundred people it has greeted, by nick and channel. They are forgotten at a restart unless `[plugins] state_dir` is set.

| | |
| --- | --- |
| Version | 1.0.0 |
| Plugin ABI | 3 |
| ferrixd | 1.4.0 or later |
| Tested with | each change to ferrixd, by its CI |
| Grants | `send_notice` |
| License | MIT OR Apache-2.0 |
| Maintainer | ferrixd, [source](https://github.com/ferrixd/ferrixd/tree/main/examples/plugins/greeter) |

```toml
[plugins.grants]
greeter = ["send_notice"]

[plugins.config.greeter]
channels = "#lobby, #help"
message = "Welcome to {channel}, {nick}! The rules are in the topic."
```

| Setting | Meaning |
| --- | --- |
| `channels` | comma-separated channels; empty greets nobody |
| `message` | the notice; `{nick}` and `{channel}` are filled in |

### faq

Answers !rules and the like with texts that editors write in the chat. Up to 100 texts, the same in all channels. Needs `[plugins] tick_secs = 1` to answer. The bot is optional: without `[plugins.bots]`, the server itself answers the `!` commands.

| | |
| --- | --- |
| Version | 3.1.0 |
| Plugin ABI | 6 |
| ferrixd | 1.17.0 or later |
| Tested with | the latest ferrixd release, by CI |
| Grants | `send_message`, `bot` |
| License | MIT |
| Maintainer | FlauschCode, [source](https://github.com/ferrixd/ferrixd-plugins/tree/main/crates/faq) |
| Download | [45-faq.wasm](https://github.com/ferrixd/ferrixd-plugins/releases/latest/download/45-faq.wasm) and [45-faq.plugin.toml](https://github.com/ferrixd/ferrixd-plugins/releases/latest/download/45-faq.plugin.toml) |
| Texts in | English, German |

```toml
[plugins]
tick_secs = 1

[plugins.grants]
"45-faq" = ["send_message", "bot"]

[plugins.bots."45-faq"]
nick = "faq"
channels = ["#lobby"]

[plugins.config."45-faq"]
editors = "alice"
```

| Setting | Meaning |
| --- | --- |
| `channels` | channels it works in; empty is all |
| `editors` | accounts that may change the texts, besides IRC operators (none) |
| `shortcuts` | `no` answers only `!faq rules`, not `!rules` (yes) |
| `cooldown_secs` | seconds until the same text comes again in a channel (10) |
| `language` | `en` or `de` (en) |
| `text_*` | own words for one text: `list`, `empty`, `unknown`, `saved`, `deleted`, `denied`, `invalid`, `full` |

### greeter

Welcomes newcomers once per account or nick, in each channel with its own words. Stores only checksums of who was greeted.

| | |
| --- | --- |
| Version | 3.1.0 |
| Plugin ABI | 6 |
| ferrixd | 1.17.0 or later |
| Tested with | the latest ferrixd release, by CI |
| Grants | `send_notice` |
| License | MIT |
| Maintainer | FlauschCode, [source](https://github.com/ferrixd/ferrixd-plugins/tree/main/crates/greeter) |
| Download | [30-greeter.wasm](https://github.com/ferrixd/ferrixd-plugins/releases/latest/download/30-greeter.wasm) and [30-greeter.plugin.toml](https://github.com/ferrixd/ferrixd-plugins/releases/latest/download/30-greeter.plugin.toml) |
| Texts in | English, German |

```toml
[plugins.grants]
"30-greeter" = ["send_notice"]

[plugins.config."30-greeter"]
channels = "#lobby"
message = "Welcome, {nick}!"
```

| Setting | Meaning |
| --- | --- |
| `channels` | channels to greet in; empty is all |
| `message` | the notice; `{nick}`, `{channel}` and `{topic}` are filled in, and a vertical bar begins a new line, up to four |
| `message #channel` | another one for this channel, with its name in lower case |
| `per_channel` | `yes` greets once in each channel instead of once in all (no) |
| `language` | `en` or `de` (en) |
| `text_*` | own words for one text: `welcome`; `message` goes before it |

### karma

Counts nick++ and nick--, remembers what for, answers !karma. Only for people who are in the channel, and not for oneself. Needs `[plugins] tick_secs = 1` to answer. The bot is optional: without `[plugins.bots]`, the server itself answers the `!` commands.

| | |
| --- | --- |
| Version | 3.1.0 |
| Plugin ABI | 6 |
| ferrixd | 1.17.0 or later |
| Tested with | the latest ferrixd release, by CI |
| Grants | `send_message`, `bot` |
| License | MIT |
| Maintainer | FlauschCode, [source](https://github.com/ferrixd/ferrixd-plugins/tree/main/crates/karma) |
| Download | [40-karma.wasm](https://github.com/ferrixd/ferrixd-plugins/releases/latest/download/40-karma.wasm) and [40-karma.plugin.toml](https://github.com/ferrixd/ferrixd-plugins/releases/latest/download/40-karma.plugin.toml) |
| Texts in | English, German |

```toml
[plugins]
tick_secs = 1

[plugins.grants]
"40-karma" = ["send_message", "bot"]

[plugins.bots."40-karma"]
nick = "karma"
channels = ["#lobby"]

[plugins.config."40-karma"]
cooldown_secs = "60"
```

| Setting | Meaning |
| --- | --- |
| `channels` | channels it works in; empty is all |
| `minus` | `no` ignores `nick--` (yes) |
| `announce` | `no` counts without saying so (yes) |
| `cooldown_secs` | seconds between two votes of one person for the same nick (60) |
| `language` | `en` or `de` (en) |
| `text_*` | own words for one text: `nobody`, `top`, `bottom`, `score`, `reason`, `none`, `new_score`, `self` |

### linkguard

Lets only people with an account post links, and closes domains to everybody. Links to allowed domains are open to everyone, those to blocked domains to nobody but operators. Names are read as browsers do, so `%61ds.example.com` is `ads.example.com`. Topics are checked, too, and private messages if the server shows them to plugins. Users of linked servers are not checked: run it there, too.

| | |
| --- | --- |
| Version | 3.1.0 |
| Plugin ABI | 6 |
| ferrixd | 1.17.0 or later |
| Tested with | the latest ferrixd release, by CI |
| Grants | none |
| License | MIT |
| Maintainer | FlauschCode, [source](https://github.com/ferrixd/ferrixd-plugins/tree/main/crates/linkguard) |
| Download | [20-linkguard.wasm](https://github.com/ferrixd/ferrixd-plugins/releases/latest/download/20-linkguard.wasm) and [20-linkguard.plugin.toml](https://github.com/ferrixd/ferrixd-plugins/releases/latest/download/20-linkguard.plugin.toml) |
| Texts in | English, German |

```toml
[plugins.config."20-linkguard"]
allow_domains = "example.org"
block_domains = "ads.example.com"
```

| Setting | Meaning |
| --- | --- |
| `allow_domains` | domains anyone may link to, with their subdomains (none) |
| `block_domains` | domains nobody may link to, with their subdomains (none) |
| `channels` | channels it applies to; empty is all |
| `language` | `en` or `de` (en) |
| `bare_domains` | links without `https://`: `no`, `path` for those like `example.org/x`, or `all`, which also stops sentences without a space after the full stop (path) |
| `text_*` | own words for one text: `blocked`, `domain` |

### llm-assistant

A bot that answers mentions through an OpenAI-compatible chat API. Shows a bot of its own and outbound HTTP. Whoever writes to the bot sends that text to the API you configure: tell your users. A cooldown per person limits the cost.

| | |
| --- | --- |
| Version | 0.1.1 |
| Plugin ABI | 4 |
| ferrixd | 1.4.0 or later |
| Tested with | each change to ferrixd, by its CI |
| Grants | `bot`, `http` |
| License | MIT OR Apache-2.0 |
| Maintainer | ferrixd, [source](https://github.com/ferrixd/ferrixd/tree/main/examples/plugins/llm-assistant) |

```toml
[plugins.grants]
llm-assistant = ["bot", "http"]

[plugins.http]
llm-assistant = ["api.openai.com"]

[plugins.bots.llm-assistant]
nick = "helper"
channels = ["#help"]

[plugins.config.llm-assistant]
model = "<your model>"
api_key = "$env:OPENAI_API_KEY"
```

| Setting | Meaning |
| --- | --- |
| `model` | the model to ask for (required) |
| `api_key` | the API key (required); `$env:NAME` reads it from the environment |
| `endpoint` | the chat-completions URL; its host must be in `[plugins.http]` |
| `system_prompt` | the instructions for the model |
| `max_tokens` | longest answer, in tokens |
| `cooldown_secs` | seconds between two questions of one person |

### matrix-bridge

Connects channels with Matrix rooms, in both directions. **It sends what people write in these channels to a homeserver, and with it to everybody in the room and their servers**: say so in the topic. A message for the operators of a channel only (`@#lobby`) is passed on as well, because ferrixd shows plugins no difference. On Matrix, an account that you make for the bridge speaks; its access token belongs in the environment of ferrixd. Invite it to the rooms that are not public; it enters them by itself. Rooms with end-to-end encryption are refused. Encrypted messages of IRC are not passed on, deletions, reactions and private messages neither. Rules for links and floods do not apply to what comes from Matrix: moderate it there, or use `ignore`. With `[plugins] state_dir`, messages from Matrix of the last ten minutes follow after a restart, up to 20 of each room; if there were more, the channel is told. Runs on one server of a network only and needs `[plugins] tick_secs = 1`.

| | |
| --- | --- |
| Version | 3.1.0 |
| Plugin ABI | 6 |
| ferrixd | 1.17.0 or later |
| Tested with | the latest ferrixd release, by CI |
| Grants | `http`, `bot` |
| License | MIT |
| Maintainer | FlauschCode, [source](https://github.com/ferrixd/ferrixd-plugins/tree/main/crates/matrix-bridge) |
| Download | [70-matrix-bridge.wasm](https://github.com/ferrixd/ferrixd-plugins/releases/latest/download/70-matrix-bridge.wasm) and [70-matrix-bridge.plugin.toml](https://github.com/ferrixd/ferrixd-plugins/releases/latest/download/70-matrix-bridge.plugin.toml) |
| Texts in | English, German |

```toml
[plugins]
tick_secs = 1

[plugins.grants]
"70-matrix-bridge" = ["http", "bot"]

[plugins.http]
"70-matrix-bridge" = ["matrix.example.org"]

[plugins.bots."70-matrix-bridge"]
nick = "matrix"
channels = ["#lobby"]

[plugins.config."70-matrix-bridge"]
homeserver = "https://matrix.example.org"
access_token = "$env:MATRIX_TOKEN"
rooms = "#lobby=#lobby:example.org"
```

| Setting | Meaning |
| --- | --- |
| `homeserver` | address of the homeserver of the account; its host has to be in `[plugins.http]`, with the port if it is not 443 |
| `access_token` | access token of the account, best as `$env:NAME` |
| `rooms` | `#channel=room` with commas between them, up to 20; a room is an alias (`#lobby:example.org`) or an ID (`!…`) |
| `ignore` | Matrix users whose messages are not shown, such as `@bot:example.org` |
| `max_lines` | lines that one message from Matrix may take in the channel (6) |
| `language` | `en` or `de` (en) |
| `text_*` | own words for one text: `linked`, `waiting`, `unlinked`, `file`, `edited`, `missing`, `more` |

### poll

Runs polls in a channel, with a time limit and one vote each. Stores checksums of who voted until the poll ends. Votes with `/vote` are seen by nobody else. Needs `[plugins] tick_secs = 1`. The bot is optional: without `[plugins.bots]`, the server itself answers the `!` commands.

| | |
| --- | --- |
| Version | 3.1.0 |
| Plugin ABI | 6 |
| ferrixd | 1.17.0 or later |
| Tested with | the latest ferrixd release, by CI |
| Grants | `send_message`, `bot` |
| License | MIT |
| Maintainer | FlauschCode, [source](https://github.com/ferrixd/ferrixd-plugins/tree/main/crates/poll) |
| Download | [48-poll.wasm](https://github.com/ferrixd/ferrixd-plugins/releases/latest/download/48-poll.wasm) and [48-poll.plugin.toml](https://github.com/ferrixd/ferrixd-plugins/releases/latest/download/48-poll.plugin.toml) |
| Texts in | English, German |

```toml
[plugins]
tick_secs = 1

[plugins.grants]
"48-poll" = ["send_message", "bot"]

[plugins.bots."48-poll"]
nick = "poll"
channels = ["#lobby"]

[plugins.config."48-poll"]
staff = "alice"
```

| Setting | Meaning |
| --- | --- |
| `channels` | channels it works in; empty is all |
| `minutes` | how long a poll takes if nothing else is said (10) |
| `accounts_only` | `yes` lets only people with an account vote (no) |
| `staff` | accounts that may end any poll, besides IRC operators (none) |
| `language` | `en` or `de` (en) |
| `text_*` | own words for one text: `started`, `stands`, `result`, `voted`, `no_poll`, `running`, `usage`, `too_long`, `time`, `number`, `account`, `denied`, `full`, `done` |

### raidguard

Closes a channel to guests while many of them rush in. People with an account always get in. Netsplits and restarts of the server are no raids. Needs `[plugins] tick_secs` above 0. The bot is optional: with it, channel operators have `/lockdown` and `/unlock`.

| | |
| --- | --- |
| Version | 3.1.0 |
| Plugin ABI | 6 |
| ferrixd | 1.17.0 or later |
| Tested with | the latest ferrixd release, by CI |
| Grants | `mode`, `send_notice`, `bot` |
| License | MIT |
| Maintainer | FlauschCode, [source](https://github.com/ferrixd/ferrixd-plugins/tree/main/crates/raidguard) |
| Download | [15-raidguard.wasm](https://github.com/ferrixd/ferrixd-plugins/releases/latest/download/15-raidguard.wasm) and [15-raidguard.plugin.toml](https://github.com/ferrixd/ferrixd-plugins/releases/latest/download/15-raidguard.plugin.toml) |
| Texts in | English, German |

```toml
[plugins]
tick_secs = 1

[plugins.grants]
"15-raidguard" = ["mode", "send_notice", "bot"]

[plugins.bots."15-raidguard"]
nick = "raidguard"
channels = ["#lobby"]

[plugins.config."15-raidguard"]
max_joins = "8"
report_channel = "#ops"
```

| Setting | Meaning |
| --- | --- |
| `channels` | channels to watch; empty is all. The commands work in every channel |
| `max_joins` | joins of guests allowed per window (8) |
| `window_secs` | length of that window (15) |
| `lock_minutes` | how long the channel stays closed (5) |
| `mode` | what the channel gets meanwhile: `M`, `m`, `i` or `none` (M) |
| `startup_secs` | no raid is seen this long after the start of the server (120) |
| `report_channel` | a channel that is told, too (none) |
| `language` | `en` or `de` (en) |
| `text_*` | own words for one text: `closed`, `locked`, `unlocked`, `report`, `not_locked`, `done`, `failed` |

### remind

Reminds people of something later, in the channel or in private. Private reminders are for people of this server, wait for the next login if need be, and need the bot. Without `[plugins.bots]` there is only `!remind`, for all to see. Needs `[plugins] tick_secs = 1`.

| | |
| --- | --- |
| Version | 3.1.0 |
| Plugin ABI | 6 |
| ferrixd | 1.17.0 or later |
| Tested with | the latest ferrixd release, by CI |
| Grants | `send_message`, `bot` |
| License | MIT |
| Maintainer | FlauschCode, [source](https://github.com/ferrixd/ferrixd-plugins/tree/main/crates/remind) |
| Download | [47-remind.wasm](https://github.com/ferrixd/ferrixd-plugins/releases/latest/download/47-remind.wasm) and [47-remind.plugin.toml](https://github.com/ferrixd/ferrixd-plugins/releases/latest/download/47-remind.plugin.toml) |
| Texts in | English, German |

```toml
[plugins]
tick_secs = 1

[plugins.grants]
"47-remind" = ["send_message", "bot"]

[plugins.bots."47-remind"]
nick = "remind"
channels = ["#lobby"]

[plugins.config."47-remind"]
max_each = "5"
```

| Setting | Meaning |
| --- | --- |
| `channels` | channels it works in; empty is all |
| `max_each` | reminders that one person may have (5) |
| `max_days` | how far ahead they may be (30) |
| `language` | `en` or `de` (en) |
| `text_*` | own words for one text: `set`, `reminder`, `list`, `item`, `private`, `nothing`, `cancelled`, `unknown`, `usage`, `too_far`, `too_many`, `remote`, `full` |

### seen

Answers !seen with when and where somebody was last active. Never repeats what was said, and keeps quiet about secret and private channels. Who says `!seen off` is forgotten and not recorded again. Needs `[plugins] tick_secs = 1` to answer. The bot is optional: without `[plugins.bots]`, the server itself answers the `!` commands.

| | |
| --- | --- |
| Version | 3.1.0 |
| Plugin ABI | 6 |
| ferrixd | 1.17.0 or later |
| Tested with | the latest ferrixd release, by CI |
| Grants | `send_message`, `bot` |
| License | MIT |
| Maintainer | FlauschCode, [source](https://github.com/ferrixd/ferrixd-plugins/tree/main/crates/seen) |
| Download | [50-seen.wasm](https://github.com/ferrixd/ferrixd-plugins/releases/latest/download/50-seen.wasm) and [50-seen.plugin.toml](https://github.com/ferrixd/ferrixd-plugins/releases/latest/download/50-seen.plugin.toml) |
| Texts in | English, German |

```toml
[plugins]
tick_secs = 1

[plugins.grants]
"50-seen" = ["send_message", "bot"]

[plugins.bots."50-seen"]
nick = "seen"
channels = ["#lobby"]

[plugins.config."50-seen"]
hide_channels = "#ops, #staff"
```

| Setting | Meaning |
| --- | --- |
| `forget_days` | days until a sighting is deleted; 0 keeps it until there is no room (0) |
| `hide_channels` | channels it says nothing about, besides secret and private ones (none) |
| `language` | `en` or `de` (en) |
| `text_*` | own words for one text: `self`, `online`, `away`, `hidden`, `now_hidden`, `now_shown`, `not_yours`, `full`, `never`, `last`, `wrote`, `wrote_private`, `joined`, `joined_private`, `left`, `left_private`, `quit`, `renamed`, `came_as`, `there`, `ago_now`, `ago_minutes`, `ago_hours`, `ago_day`, `ago_days` |

### word-filter

Blocks channel messages that contain listed words. The smallest useful plugin, and the one to read first: one file, no SDK, no dependencies. A listed word blocks a message when it occurs as a whole word, in any case. The sender sees the configured reason.

| | |
| --- | --- |
| Version | 1.0.0 |
| Plugin ABI | 3 |
| ferrixd | 1.4.0 or later |
| Tested with | each change to ferrixd, by its CI |
| Grants | none |
| License | MIT OR Apache-2.0 |
| Maintainer | ferrixd, [source](https://github.com/ferrixd/ferrixd/tree/main/examples/plugins/word-filter) |

```toml
[plugins.config.word-filter]
words = "casino, lottery"
reason = "No advertising, please"
```

| Setting | Meaning |
| --- | --- |
| `words` | comma-separated words; empty blocks nothing |
| `reason` | what the sender is told |

## Community plugins

| Plugin | What it does | ABI | ferrixd | Grants |
| --- | --- | --- | --- | --- |

<!-- catalog:end -->
