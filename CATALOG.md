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
| [antiflood](#antiflood) | Slows down floods and repeated messages, kicks repeat offenders | 3 | ≥ 1.4.0 | `send_notice`, `kick` |
| [chanbot](#chanbot) | Keeps channels open with a bot, gives accounts operator status, protects topic and modes | 4 | ≥ 1.4.0 | `bot`, `mode` |
| [example-greeter](#example-greeter) | Welcomes people who join a channel for the first time | 3 | ≥ 1.4.0 | `send_notice` |
| [greeter](#greeter) | Welcomes newcomers once per account or nick | 3 | ≥ 1.4.0 | `send_notice` |
| [karma](#karma) | Counts nick++ and nick--, answers !karma | 3 | ≥ 1.4.0 | `send_message` |
| [linkguard](#linkguard) | Lets only people with an account post links | 3 | ≥ 1.4.0 | none |
| [llm-assistant](#llm-assistant) | A bot that answers mentions through an OpenAI-compatible chat API | 4 | ≥ 1.4.0 | `bot`, `http` |
| [seen](#seen) | Answers !seen with when and where somebody was last active | 3 | ≥ 1.4.0 | `send_message` |
| [word-filter](#word-filter) | Blocks channel messages that contain listed words | 3 | ≥ 1.4.0 | none |

### antiflood

Slows down floods and repeated messages, kicks repeat offenders. Limits how many messages a person may send, and how often the same one. Operators and bots are exempt.

| | |
| --- | --- |
| Version | 2.0.0 |
| Plugin ABI | 3 |
| ferrixd | 1.4.0 or later |
| Tested with | the latest ferrixd release, by CI |
| Grants | `send_notice`, `kick` |
| License | MIT |
| Maintainer | FlauschCode, [source](https://github.com/ferrixd/ferrixd-plugins/tree/main/crates/antiflood) |
| Download | [10-antiflood.wasm](https://github.com/ferrixd/ferrixd-plugins/releases/latest/download/10-antiflood.wasm) and [10-antiflood.plugin.toml](https://github.com/ferrixd/ferrixd-plugins/releases/latest/download/10-antiflood.plugin.toml) |
| Texts in | English, German |

```toml
[plugins.grants]
"10-antiflood" = ["send_notice", "kick"]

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
| `language` | `en` or `de` (en) |
| `text_*` | own words for one text: `rate`, `repeat`, `warning`, `kick` |

### chanbot

Keeps channels open with a bot, gives accounts operator status, protects topic and modes. The bot also needs `[plugins.bots."60-chanbot"]` with a nick, and `[plugins] tick_secs` above 0.

| | |
| --- | --- |
| Version | 2.0.0 |
| Plugin ABI | 4 |
| ferrixd | 1.4.0 or later |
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
| `op_accounts` | accounts that get +o |
| `invex` | invite exceptions to restore, `#ops ~a:account mask; #x mask` |
| `check_secs` | seconds between checks (60) |
| `protect` | protected channels; empty is all of `channels` |
| `trusted_accounts` | accounts that may change topic and modes |
| `language` | `en` or `de` (en) |
| `text_*` | own words for one text: `topic`, `modes`, `ops`, `wait` |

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

### greeter

Welcomes newcomers once per account or nick. Stores only checksums of who was greeted.

| | |
| --- | --- |
| Version | 2.0.0 |
| Plugin ABI | 3 |
| ferrixd | 1.4.0 or later |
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
| `message` | the notice; `{nick}` and `{channel}` are filled in |
| `language` | `en` or `de` (en) |
| `text_*` | own words for one text: `welcome`; `message` goes before it |

### karma

Counts nick++ and nick--, answers !karma. Only for people who are in the channel, and not for oneself. Needs `[plugins] tick_secs = 1` to answer.

| | |
| --- | --- |
| Version | 2.0.0 |
| Plugin ABI | 3 |
| ferrixd | 1.4.0 or later |
| Tested with | the latest ferrixd release, by CI |
| Grants | `send_message` |
| License | MIT |
| Maintainer | FlauschCode, [source](https://github.com/ferrixd/ferrixd-plugins/tree/main/crates/karma) |
| Download | [40-karma.wasm](https://github.com/ferrixd/ferrixd-plugins/releases/latest/download/40-karma.wasm) and [40-karma.plugin.toml](https://github.com/ferrixd/ferrixd-plugins/releases/latest/download/40-karma.plugin.toml) |
| Texts in | English, German |

```toml
[plugins]
tick_secs = 1

[plugins.grants]
"40-karma" = ["send_message"]

[plugins.config."40-karma"]
cooldown_secs = "60"
```

| Setting | Meaning |
| --- | --- |
| `cooldown_secs` | seconds between two votes of one person for the same nick (60) |
| `language` | `en` or `de` (en) |
| `text_*` | own words for one text: `nobody`, `top`, `score`, `none`, `new_score`, `self` |

### linkguard

Lets only people with an account post links. Links to allowed domains are open to everyone. Users of linked servers are not checked: run it there, too.

| | |
| --- | --- |
| Version | 2.0.0 |
| Plugin ABI | 3 |
| ferrixd | 1.4.0 or later |
| Tested with | the latest ferrixd release, by CI |
| Grants | none |
| License | MIT |
| Maintainer | FlauschCode, [source](https://github.com/ferrixd/ferrixd-plugins/tree/main/crates/linkguard) |
| Download | [20-linkguard.wasm](https://github.com/ferrixd/ferrixd-plugins/releases/latest/download/20-linkguard.wasm) and [20-linkguard.plugin.toml](https://github.com/ferrixd/ferrixd-plugins/releases/latest/download/20-linkguard.plugin.toml) |
| Texts in | English, German |

```toml
[plugins.config."20-linkguard"]
allow_domains = "example.org"
```

| Setting | Meaning |
| --- | --- |
| `allow_domains` | domains anyone may link to, with their subdomains (none) |
| `channels` | channels it applies to; empty is all |
| `language` | `en` or `de` (en) |
| `bare_domains` | links without `https://`: `no`, `path` for those like `example.org/x`, or `all`, which also stops sentences without a space after the full stop (path) |
| `text_*` | own words for one text: `blocked` |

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

### seen

Answers !seen with when and where somebody was last active. Never repeats what was said, and keeps quiet about secret and private channels. Needs `[plugins] tick_secs = 1` to answer.

| | |
| --- | --- |
| Version | 2.0.0 |
| Plugin ABI | 3 |
| ferrixd | 1.4.0 or later |
| Tested with | the latest ferrixd release, by CI |
| Grants | `send_message` |
| License | MIT |
| Maintainer | FlauschCode, [source](https://github.com/ferrixd/ferrixd-plugins/tree/main/crates/seen) |
| Download | [50-seen.wasm](https://github.com/ferrixd/ferrixd-plugins/releases/latest/download/50-seen.wasm) and [50-seen.plugin.toml](https://github.com/ferrixd/ferrixd-plugins/releases/latest/download/50-seen.plugin.toml) |
| Texts in | English, German |

```toml
[plugins]
tick_secs = 1

[plugins.grants]
"50-seen" = ["send_message"]

[plugins.config."50-seen"]
hide_channels = "#ops, #staff"
```

| Setting | Meaning |
| --- | --- |
| `hide_channels` | channels it says nothing about, besides secret and private ones (none) |
| `language` | `en` or `de` (en) |
| `text_*` | own words for one text: `self`, `online`, `away`, `never`, `last`, `wrote`, `wrote_private`, `joined`, `joined_private`, `left`, `left_private`, `quit`, `renamed`, `came_as`, `there`, `ago_now`, `ago_minutes`, `ago_hours`, `ago_day`, `ago_days` |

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
