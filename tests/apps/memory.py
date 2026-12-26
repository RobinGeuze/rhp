#!/usr/bin/env python3
"""Check that a long process grows no more under rhp than under php.

    python3 tests/apps/memory.py [ROW...] [--candidate BIN] [--rounds N]
    python3 tests/apps/memory.py --worker [--candidate BIN]
    python3 tests/apps/memory.py --server [--candidate BIN]

Without --worker: each row of memory/grow.php (one kind of work: streams,
cycles, fibers, DOM, PDO, curl, ...) is done ROUNDS times after a warm-up,
under `php -n` and `rhp -n`, and the growth of the process is compared.

--worker: a Laravel queue worker runs 1000 jobs in one process
(laravel-ecosystem-13/console/worker.php; `apps.py setup` first), and its
growth between the 200th and the last job is compared.

--server: `-S` without opcache serves a page that includes a class map of
1.5 MB and 300 classes, and its growth between the 40th and the 240th request
is compared.

The limit is relative to php's own growth: twice as much, and at least
FLOOR KB more, which allocators need to settle (a leak of 64 bytes a round is
over it). The rows in COLLECTED leave garbage for the cycle collector, which
starts at 10,000 objects: they run 20 times as many rounds, so that the
warm-up is past that, and may grow COLLECTED_FLOOR KB more, as rhp's heap
settles in steps of 4 MB. A row over the limit is measured again under both, twice at most.
Exit code 1 when a row stays over it. php is $RHP_PHP or `php`, rhp $RHP or
target/release/rhp.
"""

import os
import shutil
import socket
import subprocess
import sys
import tempfile
import time
import urllib.request
from pathlib import Path

HERE = Path(__file__).resolve().parent
REPO = HERE.parent.parent
GROW = HERE / "memory/grow.php"
WORKER = HERE / "laravel-ecosystem-13"
FLOOR = 1200
COLLECTED = {"cycle", "closure-cycle"}
COLLECTED_FLOOR = 10000
# The system hands the large blocks of a request back when it likes: up to
# 9 MB either way, however many requests. A leak of 80 KB a request is over.
SERVER_FLOOR = 16000
TRIES = 3
ROUNDS = 20000


def limit(name, php):
    """The growth in KB that is allowed when php grew by `php` KB."""
    php = max(php, 0)  # one that gave memory back
    floor = SERVER_FLOOR if name == "server" else COLLECTED_FLOOR if name in COLLECTED else FLOOR
    return max(2 * php, php + floor)


def rounds_of(row, rounds):
    return rounds * 20 if row in COLLECTED else rounds


def run(cmd, **kw):
    r = subprocess.run(cmd, capture_output=True, text=True, timeout=900, **kw)
    if r.returncode != 0:
        sys.exit(f"{' '.join(map(str, cmd))}: exit {r.returncode}\n{r.stdout[-2000:]}{r.stderr[-2000:]}")
    return r.stdout


def grow(engine, row, rounds):
    out = run([engine, "-n", str(GROW), row, str(rounds)]).strip()
    try:
        return int(out)
    except ValueError:
        sys.exit(f"{engine} grow.php {row}: printed {out[-2000:]!r} instead of a number")


def worker(engine):
    """The growth from the 200th job to the last of 1000."""
    with tempfile.TemporaryDirectory(prefix="rhp-memory-") as tmp:
        db, log = Path(tmp) / "database.sqlite", Path(tmp) / "log"
        shutil.copy(WORKER / "database/database.sqlite", db)
        env = os.environ | {"DB_DATABASE": str(db), "RHP_MEMORY_LOG": str(log)}
        out = run([engine, "-n", "console/worker.php", "1000"], cwd=WORKER, env=env)
        sizes = dict(line.split() for line in log.read_text().splitlines())
        if "1000" not in sizes:
            sys.exit(f"{engine}: the worker did not finish its 1000 jobs:\n{out[-2000:]}")
        return int(sizes["1000"]) - int(sizes["200"])


def server(engine):
    """The growth from the 40th request to the 240th."""
    with tempfile.TemporaryDirectory(prefix="rhp-memory-") as tmp:
        root = Path(tmp)
        (root / "map.php").write_text(
            "<?php return [\n"
            + "".join(f"    'Vendor\\\\Package\\\\Class{i}' => __DIR__ . '/vendor/package/src/Class{i}.php',\n" for i in range(18000))
            + "];\n"
        )
        for i in range(300):
            (root / f"c{i}.php").write_text(
                f"<?php class C{i} {{ public $a = [{i}]; function f($x) {{ return fn() => $x . {i}; }} }}\n"
            )
        (root / "index.php").write_text(
            "<?php $m = require 'map.php'; for ($i = 0; $i < 300; $i++) require \"c$i.php\";\n"
            "echo count($m), (new C7)->f('x')();\n"
        )
        with socket.socket() as s:
            s.bind(("127.0.0.1", 0))
            port = s.getsockname()[1]
        cmd = [engine, "-n", "-d", "opcache.enable=0", "-S", f"127.0.0.1:{port}", "-t", tmp]
        p = subprocess.Popen(cmd, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        try:
            for _ in range(200):
                try:
                    socket.create_connection(("127.0.0.1", port)).close()
                    break
                except OSError:
                    time.sleep(0.05)
            size = {}
            for n in range(1, 241):
                with urllib.request.urlopen(f"http://127.0.0.1:{port}/", timeout=60) as r:
                    if (body := r.read()) != b"18000x7":
                        sys.exit(f"{engine}: the page is {body[:2000]!r}")
                size[n] = int(run(["ps", "-o", "rss=", "-p", str(p.pid)]))
            return size[240] - size[40]
        finally:
            p.terminate()
            p.wait()


def check(name, measure, php, rhp):
    """Print a row; True when rhp's growth is within the limit."""
    for n in range(1, TRIES + 1):
        a, b = measure(php), measure(rhp)
        allowed = limit(name, a)
        ok = b <= allowed
        print(
            f"{'ok  ' if ok else 'OVER'}  {name:<18} php {a:>7} KB  rhp {b:>7} KB  limit {allowed:>7} KB",
            flush=True,
        )
        if ok:
            return True
        # A page that the system gives or takes in one of the two.
    return False


def main(argv):
    php = os.environ.get("RHP_PHP", "php")
    rhp = os.environ.get("RHP") or str(REPO / "target/release/rhp")
    rounds, rows, laravel, served = ROUNDS, [], False, False
    args = iter(argv)
    for a in args:
        if a in ("-h", "--help"):
            print(__doc__)
            return
        if a == "--candidate":
            rhp = next(args)
        elif a == "--rounds":
            rounds = int(next(args))
        elif a == "--worker":
            laravel = True
        elif a == "--server":
            served = True
        elif a.startswith("-"):
            sys.exit(f"unknown option {a}; see --help")
        else:
            rows.append(a)
    if laravel:
        if not (WORKER / "database/database.sqlite").is_file():
            sys.exit("run `python3 tests/apps/apps.py setup laravel-ecosystem-13` first")
        over = [] if check("queue-worker", worker, php, rhp) else ["queue-worker"]
    elif served:
        over = [] if check("server", server, php, rhp) else ["server"]
    else:
        known = run([php, "-n", str(GROW), "list"]).split()
        if bad := [r for r in rows if r not in known]:
            sys.exit(f"unknown row(s): {', '.join(bad)} (known: {', '.join(known)})")
        over = [
            r
            for r in rows or known
            if not check(r, lambda engine: grow(engine, r, rounds_of(r, rounds)), php, rhp)
        ]
    if over:
        sys.exit(f"rhp grows more than php: {', '.join(over)}")


if __name__ == "__main__":
    main(sys.argv[1:])
