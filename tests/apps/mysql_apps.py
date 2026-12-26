#!/usr/bin/env python3
"""The fixture apps of mysql/apps.toml on a MySQL server, under php and under rhp.

    python3 tests/apps/mysql_apps.py list
    python3 tests/apps/mysql_apps.py setup [APP...]
    python3 tests/apps/mysql_apps.py console [APP...] [--write-known] [-- OPTIONS]
    python3 tests/apps/mysql_apps.py requests [APP...] [--write-known] [-- OPTIONS]

`setup` puts each app together in target/apps-mysql/<app>/ (the base app's
files, those of mysql/<app>/ on top, the pinned downloads, composer install)
and creates the database user. `console` is `apps.py console` (console.py has
the options and the format of the list) with three differences: every command
starts from the same database, filled once by php; what the command left in
the database (`@db`) and what it sent to the server (`@wire`) are compared
like files it wrote; and a command with `fresh = true` starts from an empty
database. The ratchet is mysql/<app>/known-passing-console.txt.

`requests` is `apps.py diff` (`rhp-difftest app` has the options): the base's
requests.toml and mysql/<app>/requests.toml through php-cgi and rhp --cgi.
Both engines start from the same database, and what the corpus left in it is
compared as the written file `@database`. The ratchet is
mysql/<app>/known-passing-requests.txt. (`state APP dump|load` is the command
the harness calls for that.)

The server:
  RHP_MYSQL_HOST, RHP_MYSQL_PORT   its address (default 127.0.0.1, 3306)
  RHP_MYSQL_PASSWORD               root's password (default root)
  RHP_MYSQL_CLIENT                 what to put before `mysql` and `mysqldump`,
                                   such as "docker exec -i <container>"; they
                                   connect to 127.0.0.1 there. Without it the
                                   programs run here, against the address above.
A server that cannot be reached is an error, never a skip. The databases
rhp_app_* are dropped and created at will.
"""

import os
import re
import shlex
import shutil
import socket
import struct
import subprocess
import sys
import threading
import time
import tomllib
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import apps as base_apps  # noqa: E402
import console  # noqa: E402

REPO = HERE.parent.parent
OVERLAYS = HERE / "mysql"
BUILT = REPO / "target" / "apps-mysql"
# Files of mysql/<app>/ that go after the base's file of that name.
APPENDED = ("console.toml", "requests.toml")
USER, PASSWORD = "rhp_app", "rhp-app-pw"


def load():
    with open(OVERLAYS / "apps.toml", "rb") as f:
        apps = tomllib.load(f)["app"]
    bases = {a["name"]: a for a in base_apps.load()}
    for a in apps:
        b = bases[a["base"]]
        a["dir"] = str(BUILT / a["name"])
        a["known_dir"] = str(OVERLAYS / a["name"])
        a["console"] = b["console"]
        a["docroot"], a["front_controller"] = b["docroot"], b["front_controller"]
        a["download"] = [d for d in b.get("download", []) if d["to"] in a["downloads"]]
        if len(a["download"]) != len(a["downloads"]):
            sys.exit(f"mysql/apps.toml: {a['name']}: unknown download")
        a["work"] = Work
    return apps


# --- the server -------------------------------------------------------------


def address():
    return os.environ.get("RHP_MYSQL_HOST", "127.0.0.1"), int(os.environ.get("RHP_MYSQL_PORT", "3306"))


def client(tool, *args, stdin=None, errors=False):
    """`mysql` or `mysqldump` as root: its output. A failure ends the run, or
    with `errors` its message follows the output."""
    prefix = shlex.split(os.environ.get("RHP_MYSQL_CLIENT", ""))
    password = os.environ.get("RHP_MYSQL_PASSWORD", "root")
    env = dict(os.environ, MYSQL_PWD=password)
    if prefix:
        # (The container has its own environment.)
        cmd = [*prefix, "env", f"MYSQL_PWD={password}", tool, "-h127.0.0.1", "-uroot", *args]
    else:
        host, port = address()
        cmd = [tool, f"-h{host}", f"-P{port}", "-uroot", *args]
    p = subprocess.run(cmd, input=stdin, capture_output=True, env=env)
    if p.returncode and not errors:
        sys.exit(f"{tool} {shlex.join(args)}: {p.stderr.decode(errors='replace')}")
    return p.stdout + (p.stderr if p.returncode else b"")


class Database:
    def __init__(self, name):
        self.name = name

    def fresh(self):
        client("mysql", "-e", f"DROP DATABASE IF EXISTS {self.name}; CREATE DATABASE {self.name} CHARACTER SET utf8mb4")

    def dump(self):
        return client("mysqldump", "--routines", "--single-transaction", self.name)

    def restore(self, sql):
        self.fresh()
        client("mysql", self.name, stdin=b"SET autocommit=0;\n" + sql + b"\nCOMMIT;\n")

    def state(self):
        """Its tables as SQL in a fixed order: to compare and to fill it from."""
        return client(
            "mysqldump", "--skip-extended-insert", "--skip-comments", "--order-by-primary", "--single-transaction",
            "--routines", "--hex-blob", self.name,
        )  # fmt: skip

    def text(self):
        """Its tables, one line for each row, in the order of the keys. (A
        view whose table is gone is an error, which is part of the text.)"""
        if self.name.encode() not in client("mysql", "-Ne", "SHOW DATABASES").split():
            return "<no database>"
        out = client(
            "mysqldump", "--skip-extended-insert", "--skip-comments", "--order-by-primary", "--single-transaction",
            "--routines", "--force", self.name, errors=True,
        )  # fmt: skip
        return out.decode("utf-8", "backslashreplace")


COMMANDS = {
    1: "QUIT", 2: "INIT_DB", 3: "QUERY", 4: "FIELD_LIST", 9: "STATISTICS", 13: "DEBUG", 14: "PING", 17: "CHANGE_USER",
    22: "STMT_PREPARE", 23: "STMT_EXECUTE", 24: "STMT_SEND_LONG_DATA", 25: "STMT_CLOSE", 26: "STMT_RESET",
    27: "SET_OPTION", 28: "STMT_FETCH", 31: "RESET_CONNECTION",
}  # fmt: skip
YEAR = 366 * 86400


def mask_epochs(p):
    """Unix times of now and up to eleven years on (Laravel's "forever" is
    ten), sent as 8-byte integers by COM_STMT_EXECUTE."""
    now, out, i = int(time.time()), b"", 0
    while i < len(p):
        n = struct.unpack("<Q", p[i : i + 8])[0] if i + 8 <= len(p) else 0
        if now - 86400 <= n <= now + 11 * YEAR:
            out, i = out + b"<EPOCH>", i + 8
        else:
            out, i = out + p[i : i + 1], i + 1
    return out


def describe(p):
    """A command packet as a line of `@wire`."""
    if p[0] == 17:  # user, NUL, length and scramble, the rest
        i = p.index(b"\0") + 1
        p = p[:i] + b"<SCRAMBLE %d>" % p[i] + p[i + 1 + p[i] :]
    elif p[0] == 23:
        p = mask_epochs(p)
    text = p[1:].decode("utf-8", "backslashreplace").replace("\0", "\\0")
    return f"{COMMANDS.get(p[0], f'COM_{p[0]}')} {text}"


def describe_login(p):
    """HandshakeResponse41 as a line of `@wire`: the scramble only by length."""
    cap, max_packet, charset = struct.unpack("<IIB", p[:9])
    user, rest = p[32:].split(b"\0", 1)
    return (
        f"LOGIN cap={cap:08x} max={max_packet} charset={charset} user={user.decode()} "
        f"auth={rest[0]} bytes, rest={re.sub(rb'(_pid.)[0-9]+', rb'<PID>', rest[1 + rest[0] :], flags=re.S)!r}"
    )


class Recorder:
    """A listener at 127.0.0.1:<port> that passes connections on to the server
    and records the commands of each. (The general log would show less, and
    is one for the whole server.)"""

    def __init__(self, port):
        self.connections, self.lock, self.live = [], threading.Lock(), 0
        self.listener = socket.socket()
        self.listener.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
        self.listener.bind(("127.0.0.1", port))
        self.listener.listen(64)
        threading.Thread(target=self.accept, daemon=True).start()

    def accept(self):
        while True:
            c, _ = self.listener.accept()
            log = []
            with self.lock:
                self.connections.append(log)
                self.live += 1
            server = socket.create_connection(address())
            for s in (c, server):
                s.setsockopt(socket.IPPROTO_TCP, socket.TCP_NODELAY, 1)
            threading.Thread(target=self.to_server, args=(c, server, log), daemon=True).start()
            threading.Thread(target=self.to_client, args=(c, server), daemon=True).start()

    def to_client(self, c, server):
        try:
            while d := server.recv(65536):
                c.sendall(d)
        except OSError:
            pass
        for s in (c, server):
            try:
                s.shutdown(socket.SHUT_RDWR)
            except OSError:
                pass

    def to_server(self, c, server, log):
        buf, first = b"", True
        try:
            while d := c.recv(65536):
                buf += d
                while len(buf) >= 4 and len(buf) >= 4 + (n := int.from_bytes(buf[:3], "little")):
                    seq, p, buf = buf[3], buf[4 : 4 + n], buf[4 + n :]
                    if first:
                        first = False
                        log.append(describe_login(p))
                    elif seq == 0 and p:
                        log.append(describe(p))
                server.sendall(d)
        except OSError:
            pass
        log.append("<closed>")
        try:
            server.shutdown(socket.SHUT_WR)
        except OSError:
            pass
        with self.lock:
            self.live -= 1

    def take(self):
        """What was recorded since the last call, once every client is gone."""
        for _ in range(250):
            if self.live == 0:
                break
            time.sleep(0.02)
        with self.lock:
            taken, self.connections = self.connections, []
        return "".join(f"== connection {i}\n" + "".join(f"{x}\n" for x in log) for i, log in enumerate(taken, 1))


# --- the console battery ----------------------------------------------------


class Work(console.Work):
    def __init__(self, app, spec, php):
        # The database is filled first: other steps may need it.
        spec = dict(spec, prepare=[app["setup"], *spec.get("prepare", [])])
        super().__init__(app, spec, php, "apps-mysql-console")
        self.db = Database(app["database"])
        self.recorder = Recorder(app["port"])

    def setup(self):
        self.db.fresh()
        super().setup()
        self.sql, self.setup_text = self.db.dump(), self.db.text()
        self.recorder.take()

    def begin(self, cmd):
        if cmd.get("fresh"):
            self.db.fresh()
        else:
            self.db.restore(self.sql)

    def effects(self, cmd, mask):
        """`@db`: the lines the command added to and removed from the
        database's text; `@wire`: the commands it sent."""
        before = [] if cmd.get("fresh") else self.setup_text.splitlines()
        after = self.db.text().splitlines()
        lines = console.difflib.unified_diff(before, after, n=0, lineterm="")
        # (The first two lines name the files; @@ lines count.)
        changed = [x[0] + mask(x[1:]) for x in lines if x[0] in "+-" and x[:3] not in ("+++", "---")]
        return {"@db": "".join(f"{x}\n" for x in changed), "@wire": mask(self.recorder.take())}


# --- the subcommands --------------------------------------------------------


def tracked(path):
    """The files of an app that git has or would take (not vendor/ and such)."""
    out = subprocess.run(
        ["git", "ls-files", "-z", "--cached", "--others", "--exclude-standard", "."], cwd=path, capture_output=True, check=True
    ).stdout  # fmt: skip
    return [Path(os.fsdecode(f)) for f in out.split(b"\0") if f and (path / os.fsdecode(f)).is_file()]


def build(a):
    d, base, over = Path(a["dir"]), HERE / a["base"], OVERLAYS / a["name"]
    d.mkdir(parents=True, exist_ok=True)
    # Files of an earlier build that neither has any more go; what is
    # installed stays.
    keep = {"vendor", "node_modules", *(dl["to"].split("/")[0] for dl in a["download"])}
    for p in d.iterdir():
        if p.name not in keep:
            console.remove(p)
    for src in (base, over):
        for rel in tracked(src):
            if rel.name.startswith("known-") or (src == over and str(rel) in APPENDED):
                continue
            (d / rel).parent.mkdir(parents=True, exist_ok=True)
            shutil.copy2(src / rel, d / rel)
    corpus = (d / "requests.toml").read_text()
    for id in a.get("without", []):
        # (A table ends at the blank or comment line before the next.)
        corpus, n = re.subn(rf'(?m)^\[\[request\]\]\nid = "{re.escape(id)}"\n(?:[^\n#]+\n)*', "", corpus)
        if n != 1:
            sys.exit(f"mysql/apps.toml: {a['name']}: no request {id}")
    (d / "requests.toml").write_text(corpus)
    for name in APPENDED:
        with open(d / name, "a") as f:
            f.write("\n" + (over / name).read_text())
    base_apps.download(a, d)
    if a["install"]:
        base_apps.run(a["install"], d)


def cmd_setup(apps):
    client(
        "mysql", "-e",
        f"CREATE USER IF NOT EXISTS '{USER}'@'%' IDENTIFIED BY '{PASSWORD}'; "
        f"GRANT ALL ON `rhp\\_app\\_%`.* TO '{USER}'@'%'",
    )  # fmt: skip
    for a in apps:
        build(a)


def cmd_requests(apps, write_known, extra):
    exe = os.environ.get("RHP_DIFFTEST") or str(REPO / "target/release/rhp-difftest")
    php = os.environ.get("RHP_PHP", "php")
    # The manifest `rhp-difftest app` finds the built apps with.
    manifest = BUILT / "apps.toml"
    manifest.write_text("".join(
        f'[[app]]\nname = "{a["name"]}"\ndocroot = "{a["docroot"]}"\nfront_controller = "{a["front_controller"]}"\n\n'
        for a in load()
    ))
    failed = []
    for a in apps:
        # The app connects to a port of its own, which this one passes on.
        recorder = Recorder(a["port"])
        Database(a["database"]).fresh()
        p = subprocess.run(
            [php, "-n", *shlex.split(a["setup"])], cwd=a["dir"], stdin=subprocess.DEVNULL, capture_output=True,
            env={"PATH": os.environ["PATH"], "HOME": a["dir"], "TZ": "UTC", "LANG": "C"},
        )  # fmt: skip
        if p.returncode:
            sys.exit(f"[{a['name']}] setup failed:\n{(p.stdout + p.stderr).decode(errors='replace')}")
        known = Path(a["known_dir"]) / "known-passing-requests.txt"
        # (Split on spaces by the harness, so relative to its directory.)
        state = f"{sys.executable} tests/apps/mysql_apps.py state {a['name']}"
        cmd = [exe, "app", a["name"], "--manifest", str(manifest), "--database", state,
               "--write-known" if write_known else "--check-known", str(known), *extra]  # fmt: skip
        print(f"[{a['name']}] $ {shlex.join(cmd)}", flush=True)
        if subprocess.run(cmd, cwd=REPO).returncode:
            failed.append(a["name"])
        recorder.take()
    if failed:
        sys.exit(f"request diff on MySQL failed for: {', '.join(failed)}")


def cmd_state(app, what):
    db = Database(app["database"])
    if what == "dump":
        sys.stdout.buffer.write(db.state())
    else:
        db.restore(sys.stdin.buffer.read())


def main(argv):
    if not argv or argv[0] in ("-h", "--help"):
        print(__doc__)
        return
    sub, rest, extra = argv[0], argv[1:], []
    if sub == "state":
        app, what = rest
        return cmd_state(base_apps.select(load(), [app])[0], what)
    if "--" in rest:
        i = rest.index("--")
        rest, extra = rest[:i], rest[i + 1 :]
    apps = base_apps.select(load(), [r for r in rest if r != "--write-known"])
    if sub == "list":
        print("\n".join(a["name"] for a in apps))
    elif sub == "setup":
        cmd_setup(apps)
    elif sub == "console":
        console.main(apps, (["--write-known"] if "--write-known" in rest else []) + extra)
    elif sub == "requests":
        cmd_requests(apps, "--write-known" in rest, extra)
    else:
        sys.exit(f"unknown command {sub!r}; see --help")


if __name__ == "__main__":
    main(sys.argv[1:])
