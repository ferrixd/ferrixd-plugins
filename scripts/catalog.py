#!/usr/bin/env python3
"""Check the plugin catalog and keep CATALOG.md in step.

    catalog.py            check catalog/*.toml and the page (CI)
    catalog.py --write    check, then write the page

Each plugin is one file in catalog/; catalog/README.md explains the fields.
The entries between the two markers in CATALOG.md are made from them. The
plugins of this repository are also compared with their source.
"""

from __future__ import annotations

import argparse
import json
import re
import sys
import tomllib
from pathlib import Path

REPO = Path(__file__).resolve().parents[1]
CATALOG = REPO / "catalog"
CRATES = REPO / "crates"
PAGE = REPO / "CATALOG.md"
# A copy of https://ferrixd.github.io/ferrixd/plugin-abi.json
ABI = CATALOG / "plugin-abi.json"
OWN = "https://github.com/ferrixd/ferrixd-plugins/tree/main/crates/"
EXAMPLES = "https://github.com/ferrixd/ferrixd/tree/main/examples/plugins/"
DOWNLOAD = "https://github.com/ferrixd/ferrixd-plugins/releases/latest/download/"
BEGIN, END = "<!-- catalog:begin (scripts/catalog.py --write) -->", "<!-- catalog:end -->"

REQUIRED = {
    "name": str, "summary": str, "kind": str, "version": str, "license": str, "maintainer": str, "source": str,
    "abi": int, "ferrixd": str, "capabilities": list, "description": str, "config": str,
}
OPTIONAL = {"revision": str, "tested": str, "language": str, "module": str, "settings": dict}
VERSION = re.compile(r"\d+\.\d+\.\d+")
# A commit ID (SHA-1 or SHA-256) or a version tag; a branch moves.
REVISION = re.compile(r"[0-9a-f]{40}|[0-9a-f]{64}|v?\d+(\.\d+)+\S*")


def triple(version: str) -> tuple[int, ...]:
    return tuple(int(part) for part in version.split("."))


def check_fields(entry: dict) -> list[str]:
    """Missing, unknown and mistyped fields."""
    problems = [f"`{key}` is missing" for key in REQUIRED if key not in entry]
    known = REQUIRED | OPTIONAL
    for key, value in entry.items():
        if key not in known:
            problems.append(f"unknown field `{key}`")
        elif type(value) is not known[key]:
            problems.append(f"`{key}` has to be a {known[key].__name__}")
    return problems


def check_entry(entry: dict, abi: dict) -> list[str]:
    """What is wrong with the values of a complete entry."""
    try:
        tables = tomllib.loads(entry["config"])
    except tomllib.TOMLDecodeError as exc:
        return [*check_values(entry), f"`config` is not valid TOML: {exc}"]
    if set(tables) != {"plugins"} or not isinstance(tables["plugins"], dict):
        return [*check_values(entry), "`config` has to hold [plugins…] tables only"]
    config = tables["plugins"]
    return check_values(entry) + check_abi(entry, abi) + check_config(entry, config) + check_kind(entry, config)


def check_values(entry: dict) -> list[str]:
    """Names, texts, addresses and version numbers."""
    problems = []
    if not re.fullmatch(r"[a-z0-9][a-z0-9-]*", entry["name"]):
        problems.append("`name` may hold a-z, 0-9 and `-`")
    for key in ("name", "summary", "version", "license", "maintainer", "language"):
        if re.search(r"[|<>\r\n]", entry.get(key, "")):
            problems.append(f"`{key}` may not hold `|`, `<`, `>` or line breaks")
    for key, value in entry.get("settings", {}).items():
        if not isinstance(value, str) or re.search(r"[|<>\r\n]", key + value):
            problems.append(f"the text of the setting `{key}` may not hold `|`, `<`, `>` or line breaks")
    if not re.fullmatch(r"https://[^\s()<>|]+", entry["source"]):
        problems.append("`source` has to be an https:// address")
    for key in ("ferrixd", "tested"):
        if key in entry and not VERSION.fullmatch(entry[key]):
            problems.append(f"`{key}` has to be a version like 1.4.0")
    if "```" in entry["config"] or re.search(r"[<>]", re.sub(r"`[^`]*`", "", entry["description"])):
        problems.append("no code fences in `config`, no HTML in `description`")
    return problems


def check_abi(entry: dict, abi: dict) -> list[str]:
    """The ABI, the ferrixd version and the capabilities have to fit together."""
    problems = []
    if entry["abi"] not in abi["supported"]:
        problems.append(f"ABI {entry['abi']} is not one of {abi['supported']}")
    elif VERSION.fullmatch(entry["ferrixd"]) and triple(entry["ferrixd"]) < triple(
        abi["levels"][str(entry["abi"])]["ferrixd"]
    ):
        problems.append(f"ferrixd {entry['ferrixd']} does not provide ABI {entry['abi']}")
    # The oldest function counts: ABI 6 added more of them to `bot` from ABI 4.
    gated: dict[str, int] = {}
    for i in abi["imports"].values():
        if "capability" in i:
            gated[i["capability"]] = min(i["since"], gated.get(i["capability"], i["since"]))
    for capability in entry["capabilities"]:
        if capability not in gated:
            problems.append(f"unknown capability {capability!r}")
        elif gated[capability] > entry["abi"]:
            problems.append(f"capability {capability!r} needs ABI {gated[capability]}")
    return problems


def modules(config: dict) -> list[str]:
    """The plugins that a [plugins] table is about."""
    return sorted({name for key in ("grants", "config", "bots") for name in config.get(key, {})})


def check_config(entry: dict, config: dict) -> list[str]:
    """The example configuration has to grant and set what the entry says."""
    problems = []
    if len(modules(config)) > 1:
        problems.append(f"`config` is for more than one plugin: {modules(config)}")
    granted = {c for caps in config.get("grants", {}).values() for c in caps}
    if granted != set(entry["capabilities"]):
        problems.append(f"`config` grants {sorted(granted)}, `capabilities` are {sorted(entry['capabilities'])}")
    used = {key for table in config.get("config", {}).values() for key in table}
    if unknown := used - set(entry.get("settings", {})):
        problems.append(f"`config` uses undocumented settings: {sorted(unknown)}")
    return problems


def check_kind(entry: dict, config: dict) -> list[str]:
    """What only official or only community plugins need."""
    problems = []
    if entry["kind"] == "community":
        if not REVISION.fullmatch(entry.get("revision", "")):
            problems.append("a community plugin needs `revision`, a commit ID or a version tag")
        if "tested" not in entry:
            problems.append("a community plugin needs `tested`, the ferrixd version it was tried with")
    elif entry["kind"] == "official":
        problems += check_official(entry, config)
    else:
        problems.append("`kind` is official or community")
    return problems


def built() -> list[str]:
    """The crates that are plugins, not libraries for them."""
    crates = {path.parent.name: tomllib.loads(path.read_text()) for path in CRATES.glob("*/Cargo.toml")}
    return sorted(name for name, crate in crates.items() if "cdylib" in crate.get("lib", {}).get("crate-type", []))


def crate_of(entry: dict) -> str:
    return entry["source"].removeprefix(OWN)


def said(crate: str) -> dict[str, set[str]]:
    """What the source of a plugin says: the module name, which begins its
    first comment, and the keys of its texts."""
    source = (CRATES / crate / "src" / "lib.rs").read_text()
    texts = re.findall(r'^    (?:key: |[A-Z_]+ )"(\w+)"', source, re.M)
    return {"module": set(re.findall(r"\A//! \*\*([\w-]+)\*\*:", source)), "texts": set(texts)}


def check_official(entry: dict, config: dict) -> list[str]:
    """An official plugin is one of this repository or an example of ferrixd."""
    if entry["source"].startswith(EXAMPLES):
        return []
    crate = crate_of(entry)
    if not entry["source"].startswith(OWN) or crate not in built():
        return ["an official plugin is in crates/, or an example of ferrixd"]
    package = tomllib.loads((REPO / "Cargo.toml").read_text())["workspace"]["package"]
    source = said(crate)
    module = "".join(source["module"])
    expected = {"version": package["version"], "license": package["license"], "module": module}
    problems = [
        f"`{key}` is {entry.get(key)!r}, the repository says {value!r}"
        for key, value in expected.items()
        if entry.get(key) != value
    ]
    documented = entry.get("settings", {}).get("text_*", "")
    if missing := sorted(key for key in source["texts"] if f"`{key}`" not in documented):
        problems.append(f"the setting `text_*` does not name {missing}")
    if modules(config) != [module]:
        problems.append(f"`config` is for {modules(config)}, the module is called {module}")
    return problems


def load() -> tuple[list[dict], list[str]]:
    """Every valid entry, and the problems of the others."""
    abi = json.loads(ABI.read_text())
    entries, problems = [], []
    for path in sorted(CATALOG.glob("*.toml")):
        try:
            entry = tomllib.loads(path.read_text())
        except tomllib.TOMLDecodeError as exc:
            problems.append(f"{path.name}: {exc}")
            continue
        found = check_fields(entry) or check_entry(entry, abi)
        if not found and entry["name"] != path.stem:
            found = [f"the file has to be called {entry['name']}.toml"]
        problems += [f"{path.name}: {problem}" for problem in found]
        if not found:
            entries.append(entry)
    listed = {e["source"] for e in entries}
    for crate in built():
        if OWN + crate not in listed and not problems:
            problems.append(f"crates/{crate} is not in the catalog")
    return entries, problems


def tested(entry: dict) -> str:
    if "tested" in entry:
        return f"ferrixd {entry['tested']}"
    # The examples are not built here, but by ferrixd (ci/plugins/plugins.py).
    return "the latest ferrixd release, by CI" if "module" in entry else "each change to ferrixd, by its CI"


def render_entry(entry: dict) -> list[str]:
    # Of a commit ID the beginning is enough; a tag is a name.
    revision = re.sub(r"^([0-9a-f]{12})[0-9a-f]{28,}$", r"\1", entry.get("revision", ""))
    caps = ", ".join(f"`{c}`" for c in entry["capabilities"]) or "none"
    source = f"[source]({entry['source']})"
    facts = [
        ("Version", entry["version"] + (f" (`{revision}`)" if revision else "")),
        ("Plugin ABI", str(entry["abi"])),
        ("ferrixd", f"{entry['ferrixd']} or later"),
        ("Tested with", tested(entry)),
        ("Grants", caps),
        ("License", entry["license"]),
        ("Maintainer", f"{entry['maintainer']}, {source}"),
    ]
    if "module" in entry:
        links = [f"[{entry['module']}{end}]({DOWNLOAD}{entry['module']}{end})" for end in (".wasm", ".plugin.toml")]
        facts.append(("Download", " and ".join(links)))
    if "language" in entry:
        facts.append(("Texts in", entry["language"]))
    lines = [f"### {entry['name']}", "", f"{entry['summary']}. {' '.join(entry['description'].split())}", ""]
    lines += ["| | |", "| --- | --- |", *(f"| {key} | {value} |" for key, value in facts), ""]
    lines += ["```toml", entry["config"].strip(), "```", ""]
    if entry.get("settings"):
        lines += ["| Setting | Meaning |", "| --- | --- |"]
        lines += [f"| `{key}` | {value} |" for key, value in entry["settings"].items()] + [""]
    return lines


def render(entries: list[dict]) -> str:
    lines = []
    for kind, title in (("official", "Official plugins"), ("community", "Community plugins")):
        chosen = [e for e in entries if e["kind"] == kind]
        lines += [f"## {title}", ""]
        lines += ["| Plugin | What it does | ABI | ferrixd | Grants |", "| --- | --- | --- | --- | --- |"]
        for e in chosen:
            caps = ", ".join(f"`{c}`" for c in e["capabilities"]) or "none"
            lines.append(f"| [{e['name']}](#{e['name']}) | {e['summary']} | {e['abi']} | ≥ {e['ferrixd']} | {caps} |")
        lines.append("")
        for e in chosen:
            lines += render_entry(e)
    return "\n".join(lines)


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--write", action="store_true", help="write the page")
    args = parser.parse_args()
    entries, problems = load()
    if problems:
        print("\n".join(problems), file=sys.stderr)
        return 1
    page = PAGE.read_text()
    head, rest = page.split(BEGIN, 1)
    tail = rest.split(END, 1)[1]
    wanted = f"{head}{BEGIN}\n\n{render(entries)}\n{END}{tail}"
    if args.write:
        PAGE.write_text(wanted)
    elif page != wanted:
        print(f"{PAGE.relative_to(REPO)} is out of date: run scripts/catalog.py --write", file=sys.stderr)
        return 1
    print(f"catalog: {len(entries)} plugins")
    return 0


if __name__ == "__main__":
    sys.exit(main())
