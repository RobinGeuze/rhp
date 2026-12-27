#!/usr/bin/env python3
"""Run frameworks' own PHPUnit suites (tests/suites/suites.toml) under php and rhp.

    python3 tests/suites/suites.py setup [NAME...]
    python3 tests/suites/suites.py run NAME --engine php|rhp|BIN --out DIR [--label L] [--part P]...
    python3 tests/suites/suites.py compare NAME [--out DIR] --ref DIR|LABEL [--ref ...]... --cand DIR|LABEL
            [--check-known] [--write-known [FILE]] [--write-flaky] [--summary FILE]
    python3 tests/suites/suites.py lock SUITE...
    python3 tests/suites/suites.py matrix

NAME is a suite or a nightly job: a job is several small suites (`job` in
suites.toml) or some of the parts of a big one (`jobs`).

`setup` clones the suite at its pinned commit into the work dir
($RHP_SUITES_DIR/<suite>, default tests/suites/work/<suite>), copies the
committed overlay (lock file, configs), unpacks the pinned downloads, runs
`composer install` from the lock and the suite's setup commands with php.

`run` runs every part (one PHPUnit process each) with ENGINE and writes
<out>/<label>/: per part the TeamCity log (read as it streams, so a crash
only loses the rest of that part), the JUnit log and stdout/stderr, plus
results.json, the outcome of every test: pass, fail, skip or crash (started,
never finished). The label defaults to the engine name.

`compare` reads results.json of one or more reference runs (php) and of the
candidate (rhp). A test is passing when it passed in every reference run and
in the candidate. With --check-known, a test in <suite>/known-passing.txt
that php passes but the candidate doesn't is a regression (exit 1); one php
doesn't pass either is reported, not failed (the environment, not rhp).
--write-known writes the passing tests (to the list, or to FILE).
With several reference runs, tests whose outcome differs between them are
flaky: --write-flaky records them in <suite>/flaky.txt, which every
comparison leaves out.

A test that php ran and the candidate did not (missing from its log, or skipped
where php passes) also fails --check-known, listed or not: a test class that is
silently left out looks like a smaller suite, not like a failure. The ones known
not to run are in <suite>/not-run.txt, each group with its reason.

The check fails as well when it could not see everything: a part that php did
not run to its end (nothing after that point was compared), a part whose
process rhp did not end properly although every test passed, and a part in
which rhp raises other warnings, notices or deprecations than php (PHPUnit
only counts those, the tests pass).

php is $RHP_PHP or `php`; rhp is $RHP or target/release/rhp; composer is
$COMPOSER or `composer`. Needs python >= 3.11 (tomllib).
"""

import argparse
import collections
import json
import os
import re
import shlex
import shutil
import signal
import socket
import subprocess
import sys
import time
import tomllib
from pathlib import Path

HERE = Path(__file__).resolve().parent
REPO = HERE.parent.parent
sys.dont_write_bytecode = True  # no __pycache__ in tests/apps
sys.path.insert(0, str(HERE.parent / "apps"))
import apps  # noqa: E402  (fetch/unpack of pinned downloads)

STATUSES = ("pass", "skip", "fail", "crash")  # worst last
LIST_HEADER = (
    "# Tests of this suite that pass under php and rhp (tests/suites/README.md).\n"
    "# One `Class::test` per line, sorted; regenerate with `suites.py compare --write-known`.\n"
)
FLAKY_HEADER = (
    "# Tests whose outcome under php differs between runs; every comparison leaves them out.\n"
    "# Regenerate with `suites.py compare --ref A --ref B --ref C --write-flaky`.\n"
)


def load():
    with open(HERE / "suites.toml", "rb") as f:
        suites = tomllib.load(f)["suite"]
    by = {s["name"]: s for s in suites}
    # A suite with a `base` runs the base's work dir under other conditions.
    return [{**{k: v for k, v in by[s["base"]].items() if k != "job"}, **s} if "base" in s else s for s in suites]


def select(suites, names):
    if not names:
        return suites
    by = {s["name"]: s for s in suites}
    bad = [n for n in names if n not in by]
    if bad:
        sys.exit(f"unknown suite(s): {', '.join(bad)} (known: {', '.join(by)})")
    return [by[n] for n in names]


def jobs(suites):
    """The nightly's jobs: name -> [(suite, parts)]. A suite runs in the job its
    `job` names (default: one of its own name); `jobs` splits parts off into
    jobs of their own. A suite with `off` (the reason) runs only by name."""
    out = {}
    for s in suites:
        if "off" in s:
            continue
        split = s.get("jobs", {})
        taken = {p for ps in split.values() for p in ps}
        rest = [p for p in s["parts"] if p not in taken]
        if rest:
            out.setdefault(s.get("job", s["name"]), []).append((s, rest))
        for j, ps in split.items():
            out.setdefault(j, []).append((s, ps))
    return out


def targets(suites, name):
    """[(suite, parts)] of a suite (all of its parts) or of a job."""
    js = jobs(suites)
    for s in suites:
        # A suite whose parts are split keeps its name for the job of the rest.
        if s["name"] == name and name not in js:
            return [(s, s["parts"])]
    if name in js:
        return js[name]
    sys.exit(f"unknown suite or job: {name} (suites: {', '.join(s['name'] for s in suites)}; jobs: {', '.join(js)})")


def work_dir(s):
    base = os.environ.get("RHP_SUITES_DIR")
    return (Path(base) if base else HERE / "work") / s.get("base", s["name"])


def sh(cmd, cwd, env=None):
    print(f"[{cwd.name}] $ {cmd if isinstance(cmd, str) else shlex.join(cmd)}", flush=True)
    subprocess.run(cmd, cwd=cwd, env=env, check=True, shell=isinstance(cmd, str))


# ---------------------------------------------------------------- setup


def clone(s):
    """The suite's work dir, at the pinned commit when it is a clone, with
    `require_dev` applied to the clone's composer.json."""
    d = work_dir(s)
    g = s.get("git")
    if g:
        if not (d / ".git").is_dir():
            d.parent.mkdir(parents=True, exist_ok=True)
            sh(["git", "clone", "--quiet", "--depth", "1", "--branch", g["ref"], g["url"], str(d)], d.parent)
        head = subprocess.run(["git", "-C", str(d), "rev-parse", "HEAD"], capture_output=True, text=True, check=True)
        if head.stdout.strip() != g["commit"]:
            sys.exit(f"{s['name']}: {d} is at {head.stdout.strip()}, the manifest pins {g['commit']}")
    d.mkdir(parents=True, exist_ok=True)
    if "require_dev" in s:
        own = subprocess.run(["git", "-C", str(d), "show", "HEAD:composer.json"], capture_output=True, check=True)
        c = json.loads(own.stdout)
        c["require-dev"] = s["require_dev"]
        c.get("config", {}).pop("lock", None)  # monolog's says false: no lock file
        (d / "composer.json").write_text(json.dumps(c, indent=4, ensure_ascii=False) + "\n")
    return d


def cmd_lock(suites):
    """Resolve the suite's composer.lock anew and copy it here."""
    composer = os.environ.get("COMPOSER") or "composer"
    for s in suites:
        d = clone(s)
        for f in s.get("overlay", []):
            if f != "composer.lock":
                shutil.copyfile(HERE / s.get("base", s["name"]) / f, d / f)
        # A lock the clone brings is its own, for other dev dependencies.
        (d / "composer.lock").unlink(missing_ok=True)
        ignore = [a for a in shlex.split(s["install"]) if a.startswith("--ignore-platform")]
        sh([composer, "update", "--no-install", "--no-scripts", "--no-plugins", "--no-interaction", "--no-progress",
            *ignore], d)
        dest = HERE / s.get("base", s["name"])
        dest.mkdir(exist_ok=True)
        shutil.copyfile(d / "composer.lock", dest / "composer.lock")


def cmd_setup(suites):
    php = os.environ.get("RHP_PHP", "php")
    composer = os.environ.get("COMPOSER") or "composer"
    for s in suites:
        d = clone(s)
        for f in s.get("overlay", []):
            shutil.copyfile(HERE / s.get("base", s["name"]) / f, d / f)
        for dl in s.get("download", []):
            src = apps.fetch(dl["url"], dl["sha256"])
            dest = d / dl["to"]
            dest.parent.mkdir(parents=True, exist_ok=True)
            print(f"[{s['name']}] unpack {src.name} -> {dl['to']}", flush=True)
            apps.unpack(src, dest)
        env = dict(os.environ)
        if s.get("install"):
            cmd = shlex.split(s["install"])
            if cmd[0] == "composer":
                cmd[0] = composer
            sh(cmd, d, env)
        for c in s.get("setup", []):
            argv = shlex.split(c)
            if argv[0] == "php":
                argv[0] = php
            sh(argv, d, env)


# ---------------------------------------------------------------- TeamCity

_TC_LINE = re.compile(r"^##teamcity\[(\w+)((?: \w+='(?:[^'|]|\|.)*')*)\s*\]\s*$")
_TC_ATTR = re.compile(r"(\w+)='((?:[^'|]|\|.)*)'")
_TC_ESC = {"'": "'", "n": "\n", "r": "\r", "|": "|", "[": "[", "]": "]", "x": "\u0085", "l": "\u2028", "p": "\u2029"}


def tc_unescape(v):
    return re.sub(r"\|(0x[0-9a-fA-F]{4}|.)", lambda m: chr(int(m.group(1)[2:], 16)) if m.group(1).startswith("0x") else _TC_ESC.get(m.group(1), m.group(1)), v)


def _class_of(hint):
    # php_qn://<file>::\Ns\Class[::method...]
    i = hint.find("::\\")
    if i < 0:
        return None
    return hint[i + 3 :].split("::", 1)[0]


def phpt_name(name, root):
    """The path of a .phpt test relative to the suite's work dir, or None for
    any other test. PHPUnit names a .phpt by its absolute path."""
    if root is None or not name.endswith(".phpt"):
        return None
    for base in (root, os.path.realpath(root)):
        if name.startswith(f"{base}/"):
            return name[len(f"{base}/") :]
    return None


def relative(name, root):
    """A data set named after a file, without the path of the work dir (some
    suites strip its first slash)."""
    for r in {str(root), os.path.realpath(root)} if root else ():
        name = name.replace(r + "/", "").replace(r.lstrip("/") + "/", "")
    return name


def parse_teamcity(text, root=None):
    """Map `Class::name` -> (status, message) from PHPUnit's TeamCity log.

    A .phpt test has no class: it is `phpt::<path below root>`, the same
    wherever the suite's work dir is.
    A test that started but never finished (the process died) is a crash.
    When a test is reported more than once, the worst outcome wins.
    """
    tests = {}
    suite_class = []
    current = None  # [key, name, outcome or None]

    def record(key, status, msg):
        old = tests.get(key)
        if old is None or STATUSES.index(status) > STATUSES.index(old[0]):
            tests[key] = (status, msg)

    def key_of(attrs):
        phpt = phpt_name(attrs.get("name", ""), root)
        if phpt:
            return f"phpt::{phpt}"
        cls = _class_of(attrs.get("locationHint", "")) or (suite_class[-1] if suite_class and suite_class[-1] else "?")
        return f"{cls}::{relative(attrs.get('name', ''), root)}"

    # (Not splitlines: PHPUnit escapes only \n and \r, so a name or message can
    # hold U+2028, a form feed or the like.)
    for line in text.split("\n"):
        m = _TC_LINE.match(line)
        if not m:
            continue
        ev = m.group(1)
        attrs = {k: tc_unescape(v) for k, v in _TC_ATTR.findall(m.group(2))}
        name = attrs.get("name", "")
        if ev == "testSuiteStarted":
            suite_class.append(_class_of(attrs.get("locationHint", "")) or (suite_class[-1] if suite_class else None))
        elif ev == "testSuiteFinished":
            if suite_class:
                suite_class.pop()
        elif ev == "testStarted":
            if current:
                record(current[0], "crash", "started, never finished")
            current = [key_of(attrs), name, None]
        elif ev in ("testFailed", "testIgnored"):
            st = "fail" if ev == "testFailed" else "skip"
            msg = attrs.get("message") or attrs.get("details", "")
            if current and current[1] == name:
                if current[2] is None or STATUSES.index(st) > STATUSES.index(current[2][0]):
                    current[2] = (st, msg)
            else:
                record(key_of(attrs), st, msg)
        elif ev == "testFinished":
            if current and current[1] == name:
                record(current[0], *(current[2] or ("pass", "")))
                current = None
    if current:
        record(current[0], "crash", "started, never finished")
    return tests


_SGR = re.compile(r"\x1b\[[0-9;]*m")
# PHPUnit's counts of what does not change a test's outcome.
ISSUES = ("Warnings", "Notices", "Deprecations", "Risky", "PHPUnit Warnings", "PHPUnit Notices", "PHPUnit Deprecations")


def parse_issues(log):
    """The issue counts on the last line PHPUnit prints (`Tests: 3, Assertions:
    5, Warnings: 1.`; without any issue `OK (3 tests, 5 assertions)`), or None
    when it did not get that far."""
    last = None
    for line in _SGR.sub("", log).split("\n"):
        if re.match(r"Tests: \d+, Assertions: \d+.*\.$", line):
            counts = dict(re.findall(r"([A-Z][A-Za-z ]*): (\d+)", line))
            last = {k: int(counts[k]) for k in ISSUES if k in counts}
        elif re.match(r"OK \(\d+ tests?, \d+ assertions?\)$", line):
            last = {}
    return last


# ---------------------------------------------------------------- run


def engine_cmd(engine):
    if engine == "php":
        return [os.environ.get("RHP_PHP", "php")]
    if engine == "rhp":
        return [os.environ.get("RHP") or str(REPO / "target/release/rhp")]
    return shlex.split(engine)


def start_server(s, d, eng, env, log):
    """The suite's built-in web server (`server`), run by the engine under test."""
    host, port = s["server"]["listen"].rsplit(":", 1)
    with socket.socket() as probe:
        if probe.connect_ex((host, int(port))) == 0:
            sys.exit(f"{s['name']}: something already listens on {host}:{port}")
    with open(log, "wb") as lf:
        p = subprocess.Popen([*eng, "-S", s["server"]["listen"], "-t", s["server"]["docroot"]], cwd=d, env=env,
                             stdin=subprocess.DEVNULL, stdout=lf, stderr=subprocess.STDOUT, start_new_session=True)
    for _ in range(100):
        with socket.socket() as probe:
            if probe.connect_ex((host, int(port))) == 0:
                return p
        time.sleep(0.1)
    os.killpg(p.pid, signal.SIGKILL)
    sys.exit(f"{s['name']}: no server on {host}:{port}: {log.read_text(errors='replace')}")


def server_of(s):
    """The table of a suite whose parts are the drivers of a database server."""
    return s.get("mysql", s.get("pgsql"))


def server_address(s):
    """RHP_MYSQL_* or RHP_PGSQL_*: host, port, user and password. PostgreSQL
    has no default port: 5432 may be a server somebody uses."""
    if "mysql" in s:
        name, prefix, port, user, password = "MySQL", "RHP_MYSQL", "3306", "root", "root"
    else:
        name, prefix, port, user, password = "PostgreSQL", "RHP_PGSQL", None, "postgres", "postgres"
    host = os.environ.get(f"{prefix}_HOST", "127.0.0.1")
    port = os.environ.get(f"{prefix}_PORT", port)
    if not port:
        sys.exit(f"{s['name']}: say which {name} server to use: {prefix}_PORT (its databases rhp_suite_* are dropped)")
    with socket.socket() as probe:
        if probe.connect_ex((host, int(port))):
            sys.exit(f"{s['name']}: no {name} server on {host}:{port} ({prefix}_HOST, {prefix}_PORT)")
    if "pgsql" in s:
        user = os.environ.get(f"{prefix}_USER", user)
    return host, port, user, os.environ.get(f"{prefix}_PASSWORD", password)


def server_config(s, d, part):
    """The suite's own PHPUnit configuration for this driver, on our server
    and with a database of its own (which the suite drops and creates)."""
    host, port, user, password = server_address(s)
    values = {"db_host": host, "db_port": port, "db_user": user, "db_password": password, "db_dbname": server_of(s)["database"]}
    src = d / server_of(s)["config"].format(part=part)
    xml = re.sub(rf'\n *<var name="({"|".join(values)})" value="[^"]*" */>', "", src.read_text())
    lines = "".join(f'\n        <var name="{k}" value="{v}"/>' for k, v in values.items())
    if xml.count("<php>") != 1:
        sys.exit(f"{s['name']}: {src} has no <php> section")
    dest = src.with_name(f"rhp-{src.name}")
    dest.write_text(xml.replace("<php>", "<php>" + lines))
    return dest


def run_part(s, d, eng, part, out):
    name = re.sub(r"[^A-Za-z0-9_.-]+", "_", part)
    tc, junit, log = out / f"{name}.teamcity", out / f"{name}.junit.xml", out / f"{name}.log"
    for p in (tc, junit):
        p.unlink(missing_ok=True)
    for r in s.get("reset", []):
        shutil.rmtree(d / r, ignore_errors=True)
        (d / r).mkdir(parents=True, exist_ok=True)
    home = out / "home"
    tmp = out / "tmp"
    home.mkdir(exist_ok=True)
    tmp.mkdir(exist_ok=True)
    env = {
        "PATH": os.environ.get("PATH", "/usr/bin:/bin"),
        "HOME": str(home),
        "TMPDIR": str(tmp),
        "TZ": "UTC",
        "LANG": "C",
        "LC_ALL": "C",
        "COLUMNS": "120",
        "NO_COLOR": "1",
        "TERM": "dumb",
        # The same php.ini for both engines and their subprocesses.
        "PHPRC": str(HERE / "php.ini"),
        "WP_PHP_BINARY": shlex.join(eng),
        **s.get("env", {}),
    }
    if "PHP_INI_SCAN_DIR" in os.environ:  # the extensions CI leaves php
        env["PHP_INI_SCAN_DIR"] = os.environ["PHP_INI_SCAN_DIR"]
    config = ["-c", str(server_config(s, d, part).relative_to(d))] if server_of(s) is not None else []
    if "pgsql" in s:
        # For a test that connects without saying where.
        env["PGHOST"], env["PGPORT"] = server_address(s)[:2]
    argv = [*eng, s["phpunit"], *s.get("args", []), *config, *shlex.split(s.get("part_args", "").format(part=part)),
            "--log-teamcity", str(tc), "--log-junit", str(junit)]
    server = start_server(s, d, eng, env, out / f"{name}.server.log") if "server" in s else None
    start = time.monotonic()
    timeout = s.get("timeout", 1800)
    timed_out = False
    with open(log, "wb") as lf:
        lf.write(f"$ {shlex.join(argv)}\n".encode())
        lf.flush()
        p = subprocess.Popen(argv, cwd=d, env=env, stdin=subprocess.DEVNULL, stdout=lf, stderr=subprocess.STDOUT,
                             start_new_session=True)
        try:
            code = p.wait(timeout=timeout)
        except subprocess.TimeoutExpired:
            timed_out = True
            os.killpg(p.pid, signal.SIGKILL)
            code = p.wait()
        finally:
            if server:
                os.killpg(server.pid, signal.SIGKILL)
                server.wait()
    secs = round(time.monotonic() - start, 1)
    tests = parse_teamcity(tc.read_text(errors="replace"), str(d)) if tc.exists() else {}
    issues = parse_issues(log.read_text(errors="replace"))
    tail = log.read_bytes()[-2000:].decode(errors="replace").strip().splitlines()
    return {"exit": code, "seconds": secs, "timeout": timed_out, "tail": tail[-5:], "issues": issues,
            "tests": {k: list(v) for k, v in tests.items()}}


def cmd_run(s, engine, out_root, label, parts):
    d = work_dir(s)
    if not d.is_dir():
        sys.exit(f"{s['name']}: no work dir {d}; run `suites.py setup {s['name']}` first")
    eng = engine_cmd(engine)
    label = label or (engine if engine in ("php", "rhp") else "cand")
    out = (Path(out_root) / s["name"] / label).resolve()
    out.mkdir(parents=True, exist_ok=True)
    res = {"suite": s["name"], "engine": shlex.join(eng), "parts": {}}
    for part in parts:
        r = run_part(s, d, eng, part, out)
        res["parts"][part] = r
        c = collections.Counter(st for st, _ in r["tests"].values())
        extra = " TIMEOUT" if r["timeout"] else ""
        print(f"{label:4} {s['name']} {part}: exit={r['exit']}{extra} {r['seconds']}s "
              + " ".join(f"{k}={c[k]}" for k in STATUSES if c[k]), flush=True)
        (out / "results.json").write_text(json.dumps(res, indent=1, sort_keys=True) + "\n")
    return res


# ---------------------------------------------------------------- compare


def flat(res):
    """test -> (status, message, part); worst outcome when a test ran in several parts."""
    t = {}
    for part, r in res["parts"].items():
        for k, (st, msg) in r["tests"].items():
            k = list_key(k)
            old = t.get(k)
            if old is None or STATUSES.index(st) > STATUSES.index(old[0]):
                t[k] = (st, msg, part)
    return t


def stopped(r):
    """Why a part's process did not run to its end, or None. (PHPUnit itself
    exits with 0, 1 or 2; php with 255 after a fatal error.)"""
    if r["timeout"]:
        return "timeout"
    if r["exit"] < 0 or r["exit"] >= 128:
        return f"exited {r['exit']}"
    if any(v[0] == "crash" for v in r["tests"].values()):
        return "a test never finished"
    return None


def issue_changes(ref, cand):
    """Per part, how the candidate's issue counts differ from php's, as
    (part, text, wrong). Fewer than php's is only wrong when no test was lost
    in that part: a test that fails early does not raise what comes after."""
    out = []
    for part, r in ref["parts"].items():
        c = cand["parts"].get(part)
        a, b = r.get("issues"), c and c.get("issues")
        if a is None or b is None or a == b:
            continue
        lost = any(st == "pass" and c["tests"].get(k, ["x"])[0] != "pass" for k, (st, _) in r["tests"].items())
        diff = [(k, a.get(k, 0), b.get(k, 0)) for k in ISSUES if a.get(k, 0) != b.get(k, 0)]
        out.append((part, ", ".join(f"{k} {x} under php, {y} under rhp" for k, x, y in diff),
                    not lost or any(y > x for _, x, y in diff)))
    return out


def list_key(k):
    """A test name as one line of a list (data set names can hold newlines)."""
    return k.replace("\n", "\\n").replace("\r", "\\r")


def read_list(p):
    if not p.exists():
        return []
    return [l for l in p.read_text().split("\n") if l and not l.startswith("#")]


def write_list(p, header, keys):
    p.write_text(header + "".join(k + "\n" for k in sorted(set(keys))))


_NORM = [
    (re.compile(r"(/[^\s'\"():]+)+/(work|tmp)/[^\s'\"():]*"), "<path>"),
    (re.compile(r"/(private/)?(tmp|var/folders)/[^\s'\"():]+"), "<tmp>"),
    (re.compile(r"#\d+"), "#N"),
    (re.compile(r"\b0x[0-9a-f]+\b"), "0x…"),
]


def reason(msg):
    first = next((l.strip() for l in (msg or "").splitlines() if l.strip()), "")
    for rx, rep in _NORM:
        first = rx.sub(rep, first)
    return first[:200] or "<no message>"


def compare(suite_name, refs, cand, known, flaky, not_run=()):
    """The comparison as data; see cmd_compare."""
    rt = [flat(r) for r in refs]
    ct = flat(cand)
    flaky = set(flaky)
    all_ref = set().union(*rt) if rt else set()
    # Unstable: outcomes differ between the php runs that ran the test. A test
    # missing from a run (its part crashed or timed out) is only incomplete:
    # it isn't passing, but it isn't flaky either (--write-flaky would park it
    # for good).
    unstable = sorted(k for k in all_ref if len({t[k][0] for t in rt if k in t}) > 1)
    incomplete = sorted(k for k in all_ref if any(k not in t for t in rt) and k not in unstable)
    skip = flaky | set(unstable)
    ref_pass = {k for k in rt[0] if all(t.get(k, ("x",))[0] == "pass" for t in rt)} - skip if rt else set()
    cand_pass = {k for k, v in ct.items() if v[0] == "pass"} - skip
    passing = ref_pass & cand_pass
    known = set(known)
    regressions = sorted(k for k in known & ref_pass if k not in cand_pass)
    env = sorted(k for k in known - ref_pass - skip if k not in cand_pass)
    new = sorted(passing - known)
    # What php ran and the candidate did not, listed in known-passing or not:
    # no trace of the test, or skipped where php passes. (What php skips too
    # depends on the machine: a data set per extension, say.)
    excused = set(not_run)
    absent = {k for k in all_ref - ct.keys() - skip if all(t.get(k, ("skip",))[0] != "skip" for t in rt)}
    absent |= {k for k in ref_pass if k in ct and ct[k][0] == "skip"}
    # Why the candidate doesn't pass what php passes: the part's crash or
    # timeout when the test never ran, else the first line of its message.
    reasons = collections.Counter()
    example = {}
    for k in sorted(ref_pass - cand_pass):
        if k in ct:
            st, msg, _ = ct[k]
            r = f"{st}: {reason(msg)}"
        else:
            part = rt[0][k][2]
            pr = cand["parts"].get(part)
            if pr is None:
                r = f"part {part} not run"
            elif pr["timeout"]:
                r = f"part {part}: timeout"
            else:
                r = f"part {part} exited {pr['exit']}: {reason(' '.join(pr['tail'][-1:]))}"
        reasons[r] += 1
        example.setdefault(r, k)
    counts = {
        "ref": collections.Counter(v[0] for v in rt[0].values()) if rt else collections.Counter(),
        "cand": collections.Counter(v[0] for v in ct.values()),
    }
    return {
        "suite": suite_name, "ref_pass": len(ref_pass), "cand_pass": len(cand_pass), "passing": sorted(passing),
        "regressions": regressions, "not_run": sorted(absent - excused), "excused": sorted(absent & excused),
        "stale": sorted(k for k in excused & ct.keys() - absent if ct[k][0] != "skip"), "env": env, "new": new, "unstable": unstable, "incomplete": incomplete,
        "reasons": reasons.most_common(), "example": example, "counts": counts,
        # A part in which php ran no test at all (a bad install, say) checks nothing.
        "dead": sorted({p for r in refs for p, v in r["parts"].items() if not v["tests"]}),
        # Nor does what comes after the point where a process stopped.
        "ref_stopped": sorted({(p, w) for r in refs for p, v in r["parts"].items() if (w := stopped(v))}),
        "cand_stopped": sorted((p, w) for p, v in cand["parts"].items() if (w := stopped(v))),
        "issues": issue_changes(refs[0], cand) if refs else [],
        "ref_total": len(rt[0]) if rt else 0, "cand_total": len(ct),
    }


def load_results(s, d, out=None):
    """results.json of a run: `d` is a label below `out` (the --out of `run`),
    or without `out` the run's own dir or the dir above the suite's."""
    if out:
        d = Path(out) / s["name"] / d
    d = Path(d)
    for p in (d / "results.json", d / s["name"] / "results.json"):
        if p.exists():
            res = json.loads(p.read_text())
            if server_of(s) is not None:
                # The parts are the drivers and run the same tests, each under
                # its own conditions: a test counts once for each of them.
                for part, r in res["parts"].items():
                    r["tests"] = {f"{part}: {k}": v for k, v in r["tests"].items()}
            return res
    sys.exit(f"{s['name']}: no results.json in {d}")


def cmd_compare(s, refs, cand, out, check_known, write_known, write_flaky, summary, top):
    sd = HERE / s["name"]
    known_p, flaky_p = sd / "known-passing.txt", sd / "flaky.txt"
    refs = [load_results(s, r, out) for r in refs]
    c = compare(s["name"], refs, load_results(s, cand, out), read_list(known_p), read_list(flaky_p),
                read_list(sd / "not-run.txt"))
    if not set().union(*(r["parts"] for r in refs)).issuperset(s["parts"]):
        # A run of some parts says nothing about the other parts' tests.
        seen = set().union(*(flat(r) for r in refs))
        c["env"] = [k for k in c["env"] if k in seen]
    rc, cc = c["counts"]["ref"], c["counts"]["cand"]
    lines = [
        f"{s['name']} ({s['title']} {s['version']}): php passes {c['ref_pass']}, rhp passes {len(c['passing'])} of them",
        "  php: " + " ".join(f"{k}={rc[k]}" for k in STATUSES if rc[k]) + f" (of {c['ref_total']})",
        "  rhp: " + " ".join(f"{k}={cc[k]}" for k in STATUSES if cc[k]) + f" (of {c['cand_total']})",
    ]
    if len(refs) > 1:
        lines.append(f"  unstable under php across {len(refs)} runs: {len(c['unstable'])}, "
                     f"missing from some run: {len(c['incomplete'])}")
    if check_known:
        lines.append(f"  known-passing: {len(read_list(known_p))}, regressions: {len(c['regressions'])}, "
                     f"not passing under php either: {len(c['env'])}, newly passing: {len(c['new'])}")
        lines.append(f"  run by php, not by rhp: {len(c['not_run'])} (and {len(c['excused'])} listed in not-run.txt)")
    if c["dead"]:
        lines.append(f"  NO TEST RAN under php in: {', '.join(c['dead'])}")
    for who, keys in (("php", c["ref_stopped"]), ("rhp", c["cand_stopped"])):
        lines += [f"  {who} DID NOT FINISH part {p}: {why}" for p, why in keys]
    for p, text, wrong in c["issues"]:
        lines.append(f"  {'OTHER ISSUES' if wrong else 'fewer issues (tests were lost)'} in part {p}: {text}")
    if c["reasons"]:
        lines.append("  why rhp doesn't pass what php passes:")
        for r, n in c["reasons"][:top]:
            lines.append(f"    {n:6d}  {r}\n            e.g. {c['example'][r]}")
    for title, keys in (("REGRESSION", c["regressions"]), ("NOT RUN", c["not_run"]),
                        ("in not-run.txt, but it runs: take it off", c["stale"]), ("not passing under php either", c["env"])):
        if check_known and keys:
            lines.append(f"  {title}:")
            lines += [f"    {k}" for k in keys[:200]]
            if len(keys) > 200:
                lines.append(f"    ... and {len(keys) - 200} more")
    text = "\n".join(lines)
    print(text, flush=True)
    if summary:
        with open(summary, "a") as f:
            f.write(f"### {s['name']}\n\n```\n{text}\n```\n\n")
    if write_flaky:
        write_list(flaky_p, FLAKY_HEADER, c["unstable"] + read_list(flaky_p))
        print(f"  wrote {flaky_p} ({len(read_list(flaky_p))} tests)")
    if write_known is not None:
        p = Path(write_known) if write_known else known_p
        # Lines of the parts this run left out stay (a job runs some of them).
        ran = set().union(*(r["parts"] for r in refs))
        keep = []
        if not ran.issuperset(s["parts"]):
            seen = set().union(*(flat(r) for r in refs))
            keep = [k for k in read_list(known_p) if k not in seen]
        write_list(p, LIST_HEADER, c["passing"] + keep)
        print(f"  wrote {p} ({len(read_list(p))} tests)")
    bad = (c["regressions"] or c["not_run"] or c["dead"] or c["ref_stopped"] or c["cand_stopped"]
           or any(wrong for _, _, wrong in c["issues"]))
    return 1 if check_known and bad else 0


def main(argv):
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = ap.add_subparsers(dest="cmd", required=True)
    p = sub.add_parser("setup")
    p.add_argument("names", nargs="*")
    p = sub.add_parser("lock")
    p.add_argument("suites", nargs="+")
    p = sub.add_parser("run")
    p.add_argument("name")
    p.add_argument("--engine", required=True)
    p.add_argument("--out", required=True)
    p.add_argument("--label")
    p.add_argument("--part", action="append", default=[])
    p = sub.add_parser("compare")
    p.add_argument("name")
    p.add_argument("--out", help="the --out of `run`; --ref and --cand are labels below it")
    p.add_argument("--ref", action="append", required=True)
    p.add_argument("--cand", required=True)
    p.add_argument("--check-known", action="store_true")
    p.add_argument("--write-known", nargs="?", const="", default=None,
                   help="write the passing tests to the suite's list, or to FILE ({suite} is replaced)")
    p.add_argument("--write-flaky", action="store_true")
    p.add_argument("--summary")
    p.add_argument("--top", type=int, default=40)
    sub.add_parser("matrix")
    a = ap.parse_args(argv)
    suites = load()
    if a.cmd == "setup":
        names = a.names or [s["name"] for s in suites if "off" not in s]
        todo = {s["name"]: s for n in names for s, _ in targets(suites, n)}
        cmd_setup(todo.values())
    elif a.cmd == "lock":
        cmd_lock(select(suites, a.suites))
    elif a.cmd == "run":
        for s, parts in targets(suites, a.name):
            if a.part:
                # A part of another job may be asked for by the suite's name.
                parts = [p for p in (s["parts"] if s["name"] == a.name else parts) if p in a.part]
            cmd_run(s, a.engine, a.out, a.label, parts)
    elif a.cmd == "compare":
        rc = 0
        for s, _ in targets(suites, a.name):
            known = a.write_known and a.write_known.replace("{suite}", s["name"])
            rc |= cmd_compare(s, a.ref, a.cand, a.out, a.check_known, known, a.write_flaky, a.summary, a.top)
        return rc
    elif a.cmd == "matrix":
        print(json.dumps([{"job": j, "mysql": any("mysql" in s for s, _ in ts), "pgsql": any("pgsql" in s for s, _ in ts)} for j, ts in jobs(suites).items()]))
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
