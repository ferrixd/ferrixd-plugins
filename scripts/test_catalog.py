#!/usr/bin/env python3
"""Tests of catalog.py: what an entry may not get wrong."""

import hashlib
import json
import os
import tempfile
import tomllib
import unittest
from pathlib import Path

import catalog
import package

ABI = json.loads(catalog.ABI.read_text())


def entry(name: str, **changes) -> dict:
    return tomllib.loads((catalog.CATALOG / f"{name}.toml").read_text()) | changes


class Entries(unittest.TestCase):
    def problems(self, name: str, **changes) -> str:
        return "\n".join(catalog.check_entry(entry(name, **changes), ABI))

    def test_the_catalog_is_valid(self):
        self.assertEqual(catalog.load()[1], [])

    def test_fields_are_complete_and_known(self):
        self.assertEqual(catalog.check_fields(entry("greeter")), [])
        self.assertIn("`name` is missing", catalog.check_fields({}))
        self.assertIn("unknown field `stars`", catalog.check_fields(entry("greeter", stars=5)))
        self.assertIn("`abi` has to be a int", catalog.check_fields(entry("greeter", abi="3")))

    def test_versions_have_to_fit(self):
        self.assertIn("not one of", self.problems("greeter", abi=9))
        self.assertIn("does not provide ABI 6", self.problems("chanbot", ferrixd="1.16.0"))
        self.assertIn("needs ABI 4", self.problems("greeter", abi=3, capabilities=["bot"]))
        # ABI 6 has more functions for bots; the capability is as old as before.
        self.assertEqual(self.problems("chanbot", abi=4, ferrixd="1.4.0"), "")

    def test_plugins_of_this_repository_name_the_current_abi(self):
        for e in catalog.load()[0]:
            if "module" in e:
                self.assertEqual(e["abi"], ABI["abi"], e["name"])

    def test_grants_have_to_match_the_configuration(self):
        self.assertIn("`config` grants", self.problems("seen", capabilities=["send_message", "kline"]))
        self.assertIn("unknown capability", self.problems("seen", capabilities=["root"]))

        both = '[plugins.grants]\nseen = ["send_message"]\nother = ["kline"]\n'
        self.assertIn("more than one plugin", self.problems("seen", config=both))

    def test_a_broken_configuration_is_reported(self):
        self.assertIn("not valid TOML", self.problems("seen", config="[plugins"))
        self.assertIn("tables only", self.problems("seen", config="[server]"))
        self.assertIn("tables only", self.problems("seen", config="plugins = 1"))

    def test_official_entries_match_the_repository(self):
        self.assertIn("the repository says", self.problems("greeter", version="9.9.9"))
        self.assertIn("the repository says", self.problems("greeter", module="31-greeter"))
        self.assertIn("an official plugin is in crates/", self.problems("greeter", source="https://example.org/greeter"))

    def test_every_text_is_documented(self):
        self.assertIn("does not name ['blocked', 'domain']", self.problems("linkguard", settings={"text_*": ""}))
        self.assertIn("top", catalog.said("karma")["texts"])
        self.assertIn("ago_days", catalog.said("seen")["texts"])

    def test_a_package_says_what_is_in_it(self):
        with tempfile.TemporaryDirectory() as tmp:
            out, modules = Path(tmp) / "out", Path(tmp)
            (modules / "seen.wasm").write_bytes(b"module")
            umask = os.umask(0o077)
            self.addCleanup(os.umask, umask)
            files = [path.name for path in package.package([entry("seen"), entry("word-filter")], out, modules)]
            self.assertEqual({(out / name).stat().st_mode & 0o777 for name in files[:2]}, {0o644})
            self.assertEqual(files, ["50-seen.wasm", "50-seen.plugin.toml", "SHA256SUMS"])
            digest = hashlib.sha256(b"module").hexdigest()
            manifest = tomllib.loads((out / "50-seen.plugin.toml").read_text())
            self.assertEqual((manifest["name"], manifest["sha256"]), ("50-seen", digest))
            self.assertIn(f"{digest}  50-seen.wasm", (out / "SHA256SUMS").read_text())

    def test_community_entries_name_a_fixed_revision(self):
        community = {"kind": "community", "source": "https://example.org/seen", "tested": "1.14.0"}
        self.assertIn("needs `revision`", self.problems("seen", **community, revision="main"))
        self.assertEqual(self.problems("seen", **community, revision="v1.2.0"), "")

    def test_nothing_can_be_smuggled_into_the_page(self):
        self.assertIn("https://", self.problems("seen", source="javascript:alert(1)"))
        self.assertIn("`summary` may not", self.problems("seen", summary="<b>x</b>"))
        for text in ("a | b", "a\nb", "a\rb", 5):
            self.assertIn("setting `x`", self.problems("seen", settings={"x": text}))
        self.assertIn("no HTML", self.problems("seen", description="<script>"))

    def test_the_page_says_what_was_tested(self):
        page = {name: "\n".join(catalog.render_entry(entry(name))) for name in ("seen", "word-filter")}
        self.assertIn("the latest ferrixd release", page["seen"])
        self.assertIn("each change to ferrixd", page["word-filter"])
        community = {"kind": "community", "tested": "1.14.0"}
        for revision, shown in (("v1.10.0-beta.2+build", "v1.10.0-beta.2+build"), ("ab" * 20, "ab" * 6)):
            text = "\n".join(catalog.render_entry(entry("seen", **community, revision=revision)))
            self.assertIn(f"(`{shown}`)", text)
            self.assertIn("ferrixd 1.14.0", text)


if __name__ == "__main__":
    unittest.main()
