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
import base64
import json
import socket
import subprocess
import tempfile
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from urllib.parse import parse_qs, unquote, urlsplit

import catalog
import package

WASM = "wasm32-unknown-unknown"
TIMEOUT = 20
SERVER = ":plugins.test"
# In place of the examples in the catalog: another language and an own text.
CHANGES = {"plugins": {"config": {
    "20-linkguard": {"text_blocked": "Links need an account."},
    "50-seen": {"language": "de"},
    # Everybody joins #lobby at once here, right after the start.
    "15-raidguard": {"channels": "#raid", "max_joins": "3", "startup_secs": "0"},
    "30-greeter": {"message": "Welcome, {nick}!|Second line."},
}}}
# Messages with a link to a domain that is not allowed, and some without.
LINKS = [
    "https://evil.example/x", "see:https://evil.example/x", "foo(https://evil.example)",
    "\x02https://evil.example/x\x02", "https://evil.example\\@example.org/", "evil.example/x",
]
# To a domain closed to everybody. The last one takes the plugin the most work.
CLOSED = ["https://%61ds.example.com/x", "xx://é.ü%61 " * 26 + "https://ａｄｓ.example.com"]
NO_LINKS = ["file.txt", "version 1.2.3", "https://example.org/x"]


def free_port() -> int:
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


class Client:
    """A minimal IRC client."""

    def __init__(self, port: int, nick: str):
        self.nick, self.buffer, self.log = nick, b"", []
        self.sock = socket.create_connection(("127.0.0.1", port), timeout=TIMEOUT)
        self.send("CAP REQ :standard-replies message-tags", f"NICK {nick}", f"USER {nick} 0 * :smoke", "CAP END")
        self.wait(" 001 ")

    def send(self, *lines: str) -> None:
        for line in lines:
            self.sock.sendall(line.encode() + b"\r\n")

    def call(self, bot: str, name: str, channel: str = "#lobby", **options) -> None:
        """Call a command of a bot in private, as clients do (draft/bot-cmds)."""
        call = {"name": name, "options": options, "channel": channel}
        value = base64.b64encode(json.dumps(call).encode()).decode()
        self.send(f"@+draft/bot-cmd={value} TAGMSG {bot}")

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


class Homeserver(ThreadingHTTPServer):
    """As much of a Matrix homeserver as matrix-bridge needs, with one room."""

    daemon_threads = True
    ROOM, USER = "!lobby:smoke", "@irc:smoke"

    def __init__(self):
        super().__init__(("127.0.0.1", 0), Homeserver.Handler)
        self.news = threading.Condition()
        self.events: list[dict] = []  # for the bridge
        self.got: dict[str, dict] = {}  # from it, by transaction
        self.busy = True
        self.read = 0  # so far, by what the bridge asks for
        threading.Thread(target=self.serve_forever, daemon=True).start()

    def say(self, *texts: str, **more) -> None:
        now = int(time.time() * 1000)
        with self.news:
            self.events += [{
                "type": "m.room.message", "sender": "@ada:smoke", "origin_server_ts": now,
                "content": {"msgtype": "m.text", "body": text, **more},
            } for text in texts]
            self.news.notify_all()

    def wait(self, needle: str) -> dict:
        """The event from the bridge that contains `needle`."""
        def find() -> dict | None:
            return next((e for e in self.got.values() if needle in e["body"]), None)

        with self.news:
            if not self.news.wait_for(find, TIMEOUT):
                raise SystemExit(f"Matrix: no {needle!r}; got {[e['body'] for e in self.got.values()]}")
            return find()

    def wait_until_read(self) -> None:
        with self.news:
            if not self.news.wait_for(lambda: self.read == len(self.events), TIMEOUT):
                raise SystemExit("Matrix: the bridge does not go on")

    def answer(self, method: str, path: str, query: dict, body: dict) -> tuple[int, dict]:
        with self.news:
            match method, path.split("/"):
                case "GET", ["account", "whoami"]:
                    return 200, {"user_id": self.USER}
                case "POST", ["join", "#lobby:example.org"]:
                    return 200, {"room_id": self.ROOM}
                case "GET", ["sync"]:
                    if json.loads(query["filter"])["room"]["rooms"] != [self.ROOM]:
                        return 400, {}
                    since = int(query.get("since", len(self.events)))
                    self.read = since
                    self.news.notify_all()
                    self.news.wait_for(lambda: len(self.events) > since, int(query.get("timeout", 0)) / 1000)
                    name = {"type": "m.room.member", "state_key": "@ada:smoke", "content": {"displayname": "Ada L."}}
                    limit = json.loads(query["filter"])["room"]["timeline"].get("limit", 0)
                    news = self.events[since:][-limit:] if limit else []
                    limited = len(news) < len(self.events) - since
                    room = {"timeline": {"events": news, "limited": limited}, "state": {"events": [name]}}
                    return 200, {"next_batch": str(len(self.events)), "rooms": {"join": {self.ROOM: room}}}
                case "GET", ["rooms", self.ROOM, "state", "m.room.encryption"]:
                    return 404, {"errcode": "M_NOT_FOUND"}
                case "PUT", ["rooms", self.ROOM, "send", "m.room.message", number]:
                    if self.busy:  # once: it has to come again
                        self.busy = False
                        return 429, {"errcode": "M_LIMIT_EXCEEDED", "retry_after_ms": 100}
                    self.got[number] = body
                    self.news.notify_all()
                    return 200, {"event_id": "$" + number}
        return 404, {"errcode": "M_UNRECOGNIZED"}

    class Handler(BaseHTTPRequestHandler):
        def do(self) -> None:
            url = urlsplit(self.path)
            query = {key: values[0] for key, values in parse_qs(url.query).items()}
            body = self.rfile.read(int(self.headers.get("Content-Length") or 0))
            path = unquote(url.path.removeprefix("/_matrix/client/v3/"))
            status, answer = 401, {"errcode": "M_UNKNOWN_TOKEN"}
            if self.headers["Authorization"] == "Bearer s3cret":
                status, answer = self.server.answer(self.command, path, query, json.loads(body or "{}"))
            data = json.dumps(answer).encode()
            self.send_response(status)
            self.send_header("Content-Length", str(len(data)))
            self.end_headers()
            self.wfile.write(data)

        do_GET = do_POST = do_PUT = do

        def log_message(self, *_) -> None:
            pass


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


def inspect(binary: str, module: Path, entry: dict) -> None:
    """The entry names the grants the module uses, and an ABI that has all it uses."""
    command = [binary, "plugin", "inspect", "--json", str(module)]
    shown = json.loads(subprocess.run(command, check=True, capture_output=True, text=True).stdout)
    if shown["problems"] or shown["notes"]:
        raise SystemExit(f"{module.name}: {shown['problems'] + shown['notes']}")
    if shown["min_abi"] > entry["abi"]:
        raise SystemExit(f"{module.name} uses ABI {shown['min_abi']}, the catalog says {entry['abi']}")
    if sorted(shown["needs"]) != sorted(entry["capabilities"]):
        raise SystemExit(f"{module.name} uses the grants {shown['needs']}, not what the catalog says")


def use(port: int) -> tuple[Client, Client, Client]:
    alice, bob = Client(port, "alice"), Client(port, "bob")
    alice.send("JOIN #lobby")
    alice.wait(" 366 ")
    alice.send("NAMES #lobby")
    if "warden" not in alice.wait(" 353 "):  # chanbot holds the channel open
        raise SystemExit(f"the bot is not in the channel: {alice.log[-1]}")
    bob.send("JOIN #lobby")
    bob.wait("Welcome, bob!")  # greeter
    bob.wait("Second line.")

    dave = Client(port, "dave")  # linkguard; slowly, or antiflood is faster
    dave.send("JOIN #lobby")
    dave.wait(" 366 ")
    for text in LINKS:
        dave.send(f"PRIVMSG #lobby :{text}")
        dave.wait("Links need an account.")
        time.sleep(2)
    for text in CLOSED:
        dave.send(f"PRIVMSG #lobby :{text}")
        dave.wait("Links to ads.example.com are not welcome")
        time.sleep(2)
    for text in NO_LINKS:
        dave.send(f"PRIVMSG #lobby :{text}")
        bob.wait(f" PRIVMSG #lobby :{text}")
        time.sleep(2)
    if any("evil.example" in line for line in bob.log):
        raise SystemExit("bob got a blocked link")

    alice.send("PRIVMSG #lobby :see https://spam.invalid/")
    alice.wait("MSG_BLOCKED")
    alice.send("PRIVMSG #lobby :see https://www.example.org/")
    bob.wait("www.example.org")
    if any("spam.invalid" in line for line in bob.log):
        raise SystemExit("bob got the blocked link")

    alice.send("PRIVMSG #lobby :bob++ for the links", "PRIVMSG #lobby :!karma bob")  # karma
    bob.wait("!karma bob")
    bob.wait("bob now has +1 karma.")
    if not bob.wait("bob has +1 karma, the last time for the links.").split(" PRIVMSG")[0].split(":")[-1].startswith("karma!"):
        raise SystemExit(f"that was not the bot: {bob.log[-1]}")

    bob.send("PRIVMSG #lobby :!seen alice")  # seen
    bob.wait("alice ist gerade online")

    alice.send("MODE #lobby +m")  # chanbot: the first to join is no operator
    alice.wait(" 482 ")
    carol = Client(port, "carol")
    carol.send("JOIN #lobby")
    carol.wait(" 366 ")
    carol.send(*["PRIVMSG #lobby :again"] * 6)  # antiflood
    carol.wait("MSG_BLOCKED")
    return alice, bob, dave


def use_commands(port: int, alice: Client, bob: Client, dave: Client) -> None:
    """The same and more through the bots, and what needs an account."""
    alice.send("REGISTER alice * correct-horse-battery")
    alice.wait("REGISTER SUCCESS")
    alice.wait("MODE #lobby +o alice")  # chanbot: at the login, without a new JOIN

    bob.call("karma", "karma")
    bob.wait("bob has +1 karma")
    bob.call("seen", "seen", nick="alice")
    bob.wait("alice ist gerade online")
    bob.call("seen", "seen-privacy", hidden=True)
    bob.wait("merke mir nichts mehr")
    alice.call("seen", "seen", nick="bob")
    alice.wait("bob möchte nicht")

    alice.call("faq", "faq-set", topic="rules", text="Be kind.")  # faq
    alice.wait("Saved: rules.")
    bob.call("faq", "faq", topic="rules")
    bob.wait("Be kind.")
    time.sleep(3)  # or antiflood is faster
    dave.send("PRIVMSG #lobby :!rules")
    bob.wait("PRIVMSG #lobby :Be kind.")

    alice.call("poll", "poll", question="Tea?", answers="Yes | No")  # poll
    bob.wait("Tea? 1) Yes 2) No.")
    bob.call("poll", "vote", number=2)
    bob.wait("Your vote in #lobby counts: No.")
    bob.call("poll", "poll-end")
    bob.wait("Only who started the poll")
    alice.call("poll", "poll-end")
    bob.wait("Tea? No 1 (100 %), Yes 0 (0 %). Votes: 1.")

    bob.call("remind", "remind", **{"in": "10s", "text": "the smoke"})  # remind
    bob.wait("I will remind you in 10 s")
    bob.wait("bob, a reminder: the smoke")

    bob.call("raidguard", "lockdown")  # raidguard: by hand, for operators only
    bob.wait("NOT_PERMITTED")
    alice.call("raidguard", "lockdown", minutes=3)
    bob.wait("For 3 min")
    erin = Client(port, "erin")
    erin.send("JOIN #lobby")
    erin.wait("JOIN_BLOCKED")
    alice.call("raidguard", "unlock")
    bob.wait("open to everybody again")
    erin.send("JOIN #lobby")
    erin.wait(" 366 ")

    alice.send("JOIN #raid")  # and by itself, until an operator ends it
    alice.wait(" 366 ")
    guests = [Client(port, f"guest{i}") for i in range(4)]
    for guest in guests:
        guest.send("JOIN #raid")
        guest.wait(" 366 " if guest is not guests[-1] else "JOIN_BLOCKED")
    alice.wait("MODE #raid +M")
    alice.send("MODE #raid -M")
    alice.wait("open to everybody again")
    guests[-1].send("JOIN #raid")
    guests[-1].wait(" 366 ")

    alice.call("warden", "deop")  # chanbot
    alice.wait("Done: -o alice in #lobby.")
    alice.call("warden", "chanbot")
    alice.wait("#lobby: ")


def use_matrix(matrix: Homeserver, alice: Client, bob: Client) -> None:
    """matrix-bridge, in both directions."""
    # What the others said and did above.
    if matrix.wait("bob now has +1 karma")["msgtype"] != "m.notice":
        raise SystemExit("a bot has to send notices")
    if "<alice> bob++ for the links" not in matrix.wait("bob++")["body"]:
        raise SystemExit("the name is missing")
    matrix.say("Hello from\nMatrix")
    bob.wait("PRIVMSG #lobby :<Ada L.> Hello from")
    bob.wait("PRIVMSG #lobby :<Ada L.> Matrix")
    alice.send("PRIVMSG #lobby :\x01ACTION \x02waves\x02 back\x01")
    if (sent := matrix.wait("* alice waves back"))["formatted_body"] != "* <b>alice</b> <b>waves</b> back":
        raise SystemExit(f"wrong formatting: {sent}")
    # Many, and then more than it can read: only that is left out, and said if
    # one after it can be read.
    matrix.say(*[f"{i} " + "word " * 100 for i in range(20)], formatted_body="<b>word</b> " * 50)
    for i in range(20):
        bob.wait(f"PRIVMSG #lobby :<Ada L.> {i} word")
    large = ['"<x>\n' * 5000] * 3
    matrix.say(*large, formatted_body="&quot;<br>" * 3000)
    matrix.wait_until_read()
    matrix.say(*large, "small")
    bob.wait("PRIVMSG #lobby :(Some messages from Matrix are missing here.)")
    bob.wait("PRIVMSG #lobby :<Ada L.> small")
    matrix.say("cat.jpg", msgtype="m.image")
    bob.wait("PRIVMSG #lobby :<Ada L.> [file: cat.jpg]")
    bob.call("matrix", "matrix")
    bob.wait("#lobby is connected with the Matrix room #lobby:example.org.")
    texts = [event["body"] for event in matrix.got.values()]
    if wrong := [text for text in texts if "Ada L." in text or "spam.invalid" in text]:
        raise SystemExit(f"these should not be on Matrix: {wrong}")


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
        package.package(plugins, work / "plugins")
        for entry in plugins:
            inspect(binary, work / "plugins" / f"{entry['module']}.wasm", entry)
            merge(config, catalog.tomllib.loads(entry["config"]))
        merge(config, CHANGES)
        matrix = Homeserver()
        host = f"127.0.0.1:{matrix.server_port}"
        merge(config, {"plugins": {
            "http": {"70-matrix-bridge": [host]},
            "config": {"70-matrix-bridge": {"homeserver": f"http://{host}/", "access_token": "s3cret"}},
        }})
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
            alice, bob, dave = use(port)
            use_commands(port, alice, bob, dave)
            use_matrix(matrix, alice, bob)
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
