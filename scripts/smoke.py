#!/usr/bin/env python3
"""Use every plugin of this repository in a real ferrixd server.

    smoke.py --binary path/to/ferrixd

Builds the plugins, installs them under the names of the catalog, starts the
server with the example configurations of catalog/*.toml, checks over IRC what
each plugin does, and that none was refused or trapped. Needs cargo with the
target wasm32-unknown-unknown, and nothing else but Python 3.11.
"""

from __future__ import annotations

import argparse
import json
import shutil
import socket
import subprocess
import tempfile
import time
from pathlib import Path

import catalog

WASM = "wasm32-unknown-unknown"
TIMEOUT = 20
SERVER = ":plugins.test"


def free_port() -> int:
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


class Client:
    """A minimal IRC client."""

    def __init__(self, port: int, nick: str):
        self.nick, self.buffer, self.log = nick, b"", []
        self.sock = socket.create_connection(("127.0.0.1", port), timeout=TIMEOUT)
        self.send("CAP REQ :standard-replies", f"NICK {nick}", f"USER {nick} 0 * :smoke", "CAP END")
        self.wait(" 001 ")

    def send(self, *lines: str) -> None:
        for line in lines:
            self.sock.sendall(line.encode() + b"\r\n")

    def wait(self, needle: str) -> str:
        """The next line that contains `needle`."""
        deadline = time.monotonic() + TIMEOUT
        while time.monotonic() < deadline:
            while b"\n" in self.buffer:
                raw, self.buffer = self.buffer.split(b"\n", 1)
                line = raw.decode("utf-8", "replace").rstrip("\r")
                self.log.append(line)
                if line.startswith("PING"):
                    self.send("PONG" + line[4:])
                if needle in line:
                    return line
            try:
                data = self.sock.recv(4096)
            except TimeoutError:
                break
            if not data:
                break
            self.buffer += data
        raise SystemExit(f"{self.nick}: no {needle!r}; got:\n" + "\n".join(self.log[-30:]))


def toml(value) -> str:
    if isinstance(value, dict):
        return "{ " + ", ".join(f"{json.dumps(k)} = {toml(v)}" for k, v in value.items()) + " }"
    return json.dumps(value, ensure_ascii=False)


def merge(into: dict, more: dict) -> dict:
    for key, value in more.items():
        if isinstance(value, dict):
            merge(into.setdefault(key, {}), value)
        else:
            into[key] = value
    return into


def use(port: int) -> None:
    alice, bob = Client(port, "alice"), Client(port, "bob")
    alice.send("JOIN #lobby")
    alice.wait(" 366 ")
    alice.send("NAMES #lobby")
    if "warden" not in alice.wait(" 353 "):  # chanbot holds the channel open
        raise SystemExit(f"the bot is not in the channel: {alice.log[-1]}")
    bob.send("JOIN #lobby")
    bob.wait("Welcome, bob!")  # greeter

    alice.send("PRIVMSG #lobby :see https://spam.invalid/")  # linkguard
    alice.wait("MSG_BLOCKED")
    alice.send("PRIVMSG #lobby :see https://www.example.org/")
    bob.wait("www.example.org")
    if any("spam.invalid" in line for line in bob.log):
        raise SystemExit("bob got the blocked link")

    alice.send("PRIVMSG #lobby :bob++", "PRIVMSG #lobby :!karma bob")  # karma
    bob.wait("!karma bob")
    bob.wait(f"{SERVER} PRIVMSG #lobby :")  # the vote, then the answer
    answer = bob.wait(f"{SERVER} PRIVMSG #lobby :")
    if "bob" not in answer or "1" not in answer:
        raise SystemExit(f"not bob's karma: {answer}")

    bob.send("PRIVMSG #lobby :!seen alice")  # seen
    answer = bob.wait(f"{SERVER} PRIVMSG #lobby :")
    if "alice" not in answer:
        raise SystemExit(f"not about alice: {answer}")

    alice.send("MODE #lobby +m")  # chanbot: the first to join is no operator
    alice.wait(" 482 ")
    carol = Client(port, "carol")
    carol.send("JOIN #lobby")
    carol.wait(" 366 ")
    carol.send(*["PRIVMSG #lobby :again"] * 6)  # antiflood
    carol.wait("MSG_BLOCKED")


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--binary", required=True, type=lambda p: Path(p).resolve(strict=True))
    binary = str(parser.parse_args().binary)
    entries, problems = catalog.load()
    if problems:
        raise SystemExit("\n".join(problems))
    plugins = [e for e in entries if "module" in e]

    build = ["cargo", "build", "--release", "--locked", "--workspace", "--target", WASM]
    subprocess.run(build, cwd=catalog.REPO, check=True)
    # Not TemporaryDirectory's default: a socket path has to be short.
    with tempfile.TemporaryDirectory(prefix="fxp-") as tmp:
        work = Path(tmp)
        (work / "plugins").mkdir()
        port = free_port()
        config = {
            "server": {
                "name": "plugins.test", "network": "plugins",
                "tls_bind": f"127.0.0.1:{free_port()}", "plain_bind": f"127.0.0.1:{port}",
            },
            "tls": {"self_signed_dev": True},
            "control": {"socket": str(work / "ctl")},
            "plugins": {"dir": str(work / "plugins")},
        }
        for entry in plugins:
            crate = entry["source"].removeprefix(catalog.OWN)
            module = catalog.REPO / "target" / WASM / "release" / f"{crate}.wasm"
            shutil.copy(module, work / "plugins" / f"{entry['module']}.wasm")
            merge(config, catalog.tomllib.loads(entry["config"]))
        path = work / "ferrixd.toml"
        path.write_text("".join(
            f"[{table}]\n" + "".join(f"{json.dumps(k)} = {toml(v)}\n" for k, v in values.items())
            for table, values in config.items()
        ))
        with (work / "log").open("w") as log:
            server = subprocess.Popen([binary, "run", "--config", str(path)], cwd=work, stdout=log, stderr=log)
        try:
            for _ in range(TIMEOUT * 10):
                try:
                    socket.create_connection(("127.0.0.1", port), 1).close()
                    break
                except OSError:
                    time.sleep(0.1)
            else:
                raise SystemExit("ferrixd did not accept connections")
            time.sleep(2)  # the bot joins at its first timer tick
            use(port)
            ctl = [binary, "ctl", "--socket", str(work / "ctl"), "--json", "plugins"]
            stats = json.loads(subprocess.run(ctl, check=True, capture_output=True, text=True).stdout)
            if sorted(p["name"] for p in stats) != sorted(e["module"] for e in plugins):
                raise SystemExit(f"not all were loaded: {stats}")
            if trapped := [p["name"] for p in stats if p["traps"]]:
                raise SystemExit(f"trapped: {trapped}")
        except (SystemExit, Exception):
            print((work / "log").read_text()[-5000:])
            raise
        finally:
            server.terminate()
            server.wait(TIMEOUT)
    print(f"smoke: {', '.join(e['name'] for e in plugins)} work")


if __name__ == "__main__":
    main()
