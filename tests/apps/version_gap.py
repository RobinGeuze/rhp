"""The gap between a php release and rhp's bump to it, for the live harnesses.

CI's php is the newest patch release; rhp reports the one it was last bumped
to (crates/rhp-builtins/src/version.rs). In between, every command that
prints PHP_VERSION differs, which says nothing about rhp. tools.py,
composer_diff.py and console.py (and `rhp-difftest app`, in Rust) compare
exactly first. Only when that fails, and only when the two engines are
different patch releases of the same minor version, do they ask whether php
printed its own PHP_VERSION at each place where rhp printed its own and
nothing else differs. Such a result counts as identical and is reported.
"""

import re
import subprocess


def engine_version(engine):
    out = subprocess.run([engine, "-n", "-r", "echo PHP_VERSION;"], capture_output=True, text=True).stdout.strip()
    return out if re.fullmatch(r"\d+\.\d+\.\d+\S*", out) else None


class VersionGap:
    def __init__(self, php, rhp):
        """`php`, `rhp`: each engine's PHP_VERSION (None: unknown)."""
        self.php, self.rhp = php, rhp
        self.open = bool(php and rhp and php != rhp and php.split(".")[:2] == rhp.split(".")[:2])
        self.seen = 0
        # A whole version: not the tail or head of a longer number.
        self.pattern = re.compile(rf"(?<!\d)(?<!\d\.)({re.escape(php)}|{re.escape(rhp)})(?!\.?\d)") if self.open else None

    @classmethod
    def between(cls, php, rhp):
        return cls(engine_version(php), engine_version(rhp))

    def only(self, a, b):
        """Whether `a` (php's) and `b` (rhp's) differ, and only in that each
        has its own engine's version at the same places. Text, bytes, or
        lists and dicts of them."""
        return self.open and a != b and self._equal(a, b)

    def _equal(self, a, b):
        if a == b:
            return True
        if type(a) is not type(b):
            return False
        if isinstance(a, dict):
            return a.keys() == b.keys() and all(self._equal(a[k], b[k]) for k in a)
        if isinstance(a, (list, tuple)):
            return len(a) == len(b) and all(map(self._equal, a, b))
        if isinstance(a, bytes):
            a, b = a.decode("latin-1"), b.decode("latin-1")
        if not isinstance(a, str):
            return False
        # Text and versions alternate, so equal lengths line them up.
        x, y = self.pattern.split(a), self.pattern.split(b)
        return len(x) == len(y) and all(p == q or (i % 2 == 1 and (p, q) == (self.php, self.rhp))
                                        for i, (p, q) in enumerate(zip(x, y)))

    def note(self):
        """The mark on a result that only() accepted; counts it."""
        self.seen += 1
        return f"  (but for PHP_VERSION: {self.php} / {self.rhp})"

    def report(self):
        """The summary line, or "" when no result needed the mask."""
        if not self.seen:
            return ""
        return (f"php is {self.php}, rhp reports {self.rhp}: {self.seen} result(s) differ only in PHP_VERSION "
                "and count as identical")
