#!/usr/bin/env python3
"""Instructions per warm web request (macOS).

    python3 tests/bench/request.py [--requests N] [--filter SUBSTR]
        [--root DOCROOT --path /uri ...] BIN...

Starts each BIN's built-in web server (`BIN -n -S`, opcache on, one
process) and reads its retired instructions (proc_pid_rusage) before and
after every request. Prints the instructions used up to listening, the
first request (compile everything), and the minimum of the later ones,
whose first two are left out: a warm request, as an FPM worker serves it.
The count barely moves with the load of the machine.

Without --root it runs its own pages, written to a temporary directory:

- empty: request startup and shutdown alone
- include: 400 cached files that do nothing
- once: 400 require_once of a file already included
- class: 400 cached files, each a class with 10 methods extending a base
  class and implementing an interface
- variance: 200 cached classes whose return type must be autoloaded to
  check it against the parent's
- autoload: 400 classes through spl_autoload_register
- sites: 1000 distinct call sites, each run once

With --root it asks for the --path URIs of an application, for example
the fixtures of tests/apps after `apps.py setup`:

    request.py --root tests/apps/laravel-13/public --path /hello/world php rhp
"""

import argparse
import ctypes
import os
import socket
import subprocess
import sys
import tempfile
import time
from pathlib import Path

INI = [
    "opcache.enable=1",
    "opcache.enable_cli=1",
    "opcache.jit=disable",
    "opcache.file_update_protection=0",
    "opcache.max_accelerated_files=20000",
    "opcache.memory_consumption=256",
]

METHODS = "".join(
    f"  public function m{i}(int $a, ?string $b = null): int {{ return $a; }}\n" for i in range(10)
)
BASE = (
    "<?php\ninterface I { function m1(int $a, ?string $b = null): int; }\n"
    f"abstract class Base {{ protected $p = 1;\n{METHODS}}}\n"
    "interface R {}\nclass VBase { function get(): ?R { return null; } }\n"
)


def write_pages(root):
    """The built-in pages below `root`; their names."""

    def put(name, text):
        p = root / name
        p.parent.mkdir(exist_ok=True)
        p.write_text(text)

    head = "<?php\nrequire __DIR__ . '/lib/base.php';\n"
    put("lib/base.php", BASE)
    for i in range(400):
        put(f"lib/n{i}.php", f"<?php\nreturn {i};\n")
        put(f"lib/C{i}.php", f"<?php\nclass C{i} extends Base implements I {{\n{METHODS}}}\n")
    for i in range(200):
        put(f"lib/V{i}.php", f"<?php\nclass V{i} extends VBase {{ function get(): ?R{i} {{ return null; }} }}\n")
        put(f"lib/R{i}.php", f"<?php\nclass R{i} implements R {{}}\n")
    loader = "spl_autoload_register(function ($c) { require __DIR__ . \"/lib/$c.php\"; });\n"
    pages = {
        "empty": "<?php\n",
        "include": head + "$t = 0; for ($i = 0; $i < 400; $i++) { $t += require __DIR__ . \"/lib/n$i.php\"; } echo $t;\n",
        "once": head + "for ($i = 0; $i < 400; $i++) { require_once __DIR__ . '/lib/base.php'; } echo $i;\n",
        "class": head + "for ($i = 0; $i < 400; $i++) { require __DIR__ . \"/lib/C$i.php\"; } echo $i;\n",
        "variance": head + loader + "for ($i = 0; $i < 200; $i++) { require __DIR__ . \"/lib/V$i.php\"; } echo $i;\n",
        "autoload": head + loader + "$t = 0; for ($i = 0; $i < 400; $i++) { $c = \"C$i\"; $t += (new $c)->m2(1); } echo $t;\n",
        "sites": "<?php\nclass Q { function m() { return 1; } static function s() { return 1; } }\n"
        "function f($a) { return $a; }\nfunction t($o, $s) { $t = 0;\n"
        + "$t += f(1); $t += strlen($s); $t += $o->m(); $t += Q::s();\n" * 250
        + "return $t; }\necho t(new Q, 'abc');\n",
    }
    for name, text in pages.items():
        put(name + ".php", text)
    return list(pages)


LIBPROC = ctypes.CDLL("/usr/lib/libproc.dylib") if sys.platform == "darwin" else None


def instructions(pid):
    # struct rusage_info_v4: a 16-byte uuid, then u64s; ri_instructions is the 30th.
    buf = (ctypes.c_uint64 * 64)()
    if LIBPROC.proc_pid_rusage(pid, 4, buf) != 0:
        raise OSError("proc_pid_rusage failed")
    return buf[2 + 29]


def get(port, uri):
    s = socket.create_connection(("127.0.0.1", port), timeout=300)
    s.sendall(f"GET {uri} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n".encode())
    out = b""
    while chunk := s.recv(65536):
        out += chunk
    s.close()
    return out


class Server:
    def __init__(self, binary, root):
        with socket.socket() as s:
            s.bind(("127.0.0.1", 0))
            self.port = s.getsockname()[1]
        cmd = [binary, "-n"]
        for d in INI:
            cmd += ["-d", d]
        cmd += ["-S", f"127.0.0.1:{self.port}", "-t", str(root)]
        env = {"PATH": os.environ["PATH"], "HOME": os.environ.get("HOME", "/"), "TZ": "UTC"}
        self.p = subprocess.Popen(cmd, env=env, cwd=root, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        for _ in range(600):
            try:
                socket.create_connection(("127.0.0.1", self.port)).close()
                break
            except OSError:
                if self.p.poll() is not None:
                    sys.exit(f"{binary}: the server did not start")
                time.sleep(0.05)
        self.started = self.settled()

    def settled(self):
        """The count once the server is idle again (it frees the request
        after the client has the response)."""
        a = instructions(self.p.pid)
        while True:
            time.sleep(0.03)
            b = instructions(self.p.pid)
            if b - a < 20000:
                return b
            a = b

    def request(self, uri):
        a = instructions(self.p.pid)
        out = get(self.port, uri)
        return self.settled() - a, out

    def stop(self):
        self.p.terminate()
        self.p.wait()


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--requests", type=int, default=10, help="requests per page (at least 3)")
    ap.add_argument("--filter", default="")
    ap.add_argument("--root")
    ap.add_argument("--path", action="append", default=[])
    ap.add_argument("bins", nargs="+")
    a = ap.parse_args()
    if LIBPROC is None:
        sys.exit("request.py reads instruction counts through macOS's proc_pid_rusage")
    with tempfile.TemporaryDirectory() as tmp:
        if a.root:
            root = Path(a.root).resolve()
            uris = a.path or ["/"]
        else:
            root = Path(tmp).resolve()
            uris = [f"/{n}.php" for n in write_pages(root) if a.filter in n]
        print("%-24s %-34s %9s %9s %9s" % ("page", "engine", "listen", "first", "warm"))
        for uri in uris:
            body = None
            for b in a.bins:
                s = Server(b, root)
                counts = []
                for _ in range(max(a.requests, 3)):
                    n, out = s.request(uri)
                    counts.append(n)
                s.stop()
                status, _, rest = out.partition(b"\r\n")
                this = rest.partition(b"\r\n\r\n")[2]
                if not a.root:
                    if b" 200 " not in status:
                        sys.exit(f"{uri}: {b} answers {status.decode()}")
                    if body is not None and this != body:
                        sys.exit(f"{uri}: {b} prints something else")
                    body = this
                print("%-24s %-34s %8.1fM %8.1fM %8.3fM" % (uri, b[-34:], s.started / 1e6, counts[0] / 1e6, min(counts[2:]) / 1e6), flush=True)


if __name__ == "__main__":
    main()
