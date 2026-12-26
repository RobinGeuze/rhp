#!/usr/bin/env python3
"""Unit tests of the harnesses' helpers: tools.py, composer_diff.py, console.py,
mysql_apps.py, memory.py and apps.py.

    python3 tests/apps/harness_test.py
"""

import contextlib
import sqlite3
import struct
import sys
import tempfile
import time
import types
import unittest
from pathlib import Path

sys.dont_write_bytecode = True  # no __pycache__ in the tree
sys.path.insert(0, str(Path(__file__).resolve().parent))
import apps  # noqa: E402
import composer_diff  # noqa: E402
import console  # noqa: E402
import memory  # noqa: E402
import mysql_apps  # noqa: E402
import tools  # noqa: E402
from version_gap import VersionGap  # noqa: E402

CS_A = """Loaded config default.
   1) src/B.php
      ---------- begin diff ----------
-x
+y
      ----------- end diff -----------

   2) src/A.php
      ---------- begin diff ----------
-a
+b
      ----------- end diff -----------


Found 2 of 5 files that can be fixed in 0.1 seconds, 20.00 MB memory used
"""

CS_B = """Loaded config default.
   1) src/A.php
      ---------- begin diff ----------
-a
+b
      ----------- end diff -----------

   2) src/B.php
      ---------- begin diff ----------
-x
+y
      ----------- end diff -----------


Found 2 of 5 files that can be fixed in 0.3 seconds, 21.00 MB memory used
"""

RECTOR_A = """2 files with changes
====================

1) src/B.php:3

    ---------- begin diff ----------
@@ Line 3 @@
-x
+y
    ----------- end diff -----------

Applied rules:
 * FooRector


2) src/A.php:7

    ---------- begin diff ----------
@@ Line 7 @@
-a
+b
    ----------- end diff -----------

Applied rules:
 * BarRector


 [OK] 2 files would have been changed (dry-run) by Rector
"""


class Unorder(unittest.TestCase):
    def test_text_blocks_sorted(self):
        self.assertEqual(tools.unorder(CS_A).split("Found")[0], tools.unorder(CS_B).split("Found")[0])

    def test_text_keeps_content(self):
        a = tools.unorder(CS_A)
        self.assertIn("Loaded config default.\n", a)
        self.assertEqual(a.count("#) src/"), 2)
        self.assertTrue(a.rstrip().endswith("memory used"))
        self.assertNotEqual(tools.unorder(CS_A), tools.unorder(CS_A.replace("+b", "+c")))

    def test_number_padding(self):
        a = "   9) src/A.php\n  10) src/B.php\nFound 2 of 2 files\n"
        b = "   9) src/B.php\n  10) src/A.php\nFound 2 of 2 files\n"
        self.assertEqual(tools.unorder(a), tools.unorder(b))

    def test_rector_blocks(self):
        swapped = RECTOR_A.replace("src/B.php:3", "TMP").replace("src/A.php:7", "src/B.php:3").replace("TMP", "src/A.php:7")
        swapped = swapped.replace("FooRector", "TMP").replace("BarRector", "FooRector").replace("TMP", "BarRector")
        swapped = swapped.replace("Line 3", "TMP").replace("Line 7", "Line 3").replace("TMP", "Line 7")
        swapped = swapped.replace("-x\n+y", "TMP").replace("-a\n+b", "-x\n+y").replace("TMP", "-a\n+b")
        self.assertEqual(tools.unorder(RECTOR_A), tools.unorder(swapped))
        self.assertIn(" [OK] 2 files", tools.unorder(RECTOR_A))

    def test_json_sorted_by_file(self):
        a = '{"files":[{"name":"b.php","diff":"1"},{"name":"a.php","diff":"2"}],"changed_files":["b","a"]}'
        b = '{"files":[{"name":"a.php","diff":"2"},{"name":"b.php","diff":"1"}],"changed_files":["a","b"]}'
        self.assertEqual(tools.unorder(a), tools.unorder(b))

    def test_json_keeps_other_lists(self):
        a = '{"rules":["b","a"]}'
        self.assertNotEqual(tools.unorder(a), tools.unorder('{"rules":["a","b"]}'))

    def test_plain_text_unchanged(self):
        self.assertEqual(tools.unorder("no blocks here\n"), "no blocks here\n")


class Normalise(unittest.TestCase):
    def test_worker_label(self):
        t = tools.normalise("peak 10 MB (the spawned worker)", [])
        self.assertEqual(t, tools.normalise("peak 12 MB (the forked worker)", []))
        self.assertEqual(
            tools.normalise("(largest of 2 spawned workers)", []), tools.normalise("(largest of 2 forked workers)", [])
        )

    def test_binary_paths_absolute_only(self):
        self.assertTrue(all(Path(b).is_absolute() for b in tools.binary_paths(sys.executable, sys.executable)))


class Platform(unittest.TestCase):
    def test_owner(self):
        self.assertEqual(composer_diff.platform_owner("ext-mbstring"), "mbstring")
        self.assertEqual(composer_diff.platform_owner("lib-curl-openssl"), "curl")
        self.assertEqual(composer_diff.platform_owner("lib-icu-uca"), "intl")
        self.assertEqual(composer_diff.platform_owner("lib-pdo_sqlite-sqlite"), "pdo_sqlite")
        self.assertIsNone(composer_diff.platform_owner("php-64bit"))

    def test_only_common(self):
        text = "composer   2.11.1  Composer package\next-gd     8.5.12  The gd PHP extension\nlib-icu    79.1    The ICU unicode\next-json   8.5.12  The json PHP extension\n"
        self.assertEqual(
            composer_diff.only_common(text, {"json"}),
            "composer 2.11.1 Composer package\next-json 8.5.12 The json PHP extension\n",
        )

    def test_zlib_not_masked(self):
        # rhp reports the zlib it links, the one php links (libraries.md).
        a = composer_diff.mask("lib-zlib 1.3.1 The zlib library\n", [])
        self.assertNotEqual(a, composer_diff.mask("lib-zlib 1.2.12 The zlib library\n", []))

    def test_openssl_masked(self):
        a = composer_diff.mask("OpenSSL version: OpenSSL 4.0.3 29 Sep 2026\nlib-openssl 4.0.3 OpenSSL 4.0.3\n", [])
        b = composer_diff.mask("OpenSSL version: OpenSSL 4.1.0 23 Oct 2026\nlib-openssl 4.1.0 OpenSSL 4.1.0\n", [])
        self.assertEqual(a, b)


class ConsoleTimeMasks(unittest.TestCase):
    W = (1_800_000_000.4, 1_800_000_003.9)  # the command ran for 3.5 seconds

    MASKS = [{"name": n, "re": console.BUILTINS[n][0], "timed": console.BUILTINS[n][1], "in": ["stdout"]}
             for n in ("now-epoch", "now-datetime")]

    def mask(self, text, window=W, keep=frozenset()):
        return console.masked(text, "stdout", "c", self.MASKS, [], window, keep)

    def test_during_the_run(self):
        self.assertEqual(self.mask("t=1800000002 at 2027-01-15 08:00:03"), "t=<NOW> at <NOWDT>")
        self.assertEqual(self.mask("1799999999 1800000005"), "<NOW> <NOW>")  # 2 s slack

    def test_whole_minutes_away(self):
        # A TTL or schedule: the offset stays in the placeholder, so php's
        # now+1h and a candidate's now (or now+2h) do not compare equal.
        self.assertEqual(self.mask("1800003601 1800007200"), "<NOW+3600s> <NOW+7200s>")
        self.assertEqual(self.mask("2027-01-15 09:00:02"), "<NOWDT+3600s>")

    def test_short_ttl(self):
        # Cache::remember('r', 10, ...) or WordPress's 5 s error cache: a window
        # of seconds can't tell +5 from +10, so both runs get the same tag.
        self.assertEqual(self.mask("1800000012 1800000300"), "<NOW+short> <NOW+short>")
        self.assertEqual(self.mask("1800000013", (1_800_000_001.2, 1_800_000_004.8)), "<NOW+short>")

    def test_long_run_keeps_the_round_offset(self):
        # A 2-minute run: now+1h is still +3600, not the minute nearest the middle.
        self.assertEqual(self.mask("1800003630", (1_800_000_000.0, 1_800_000_120.0)), "<NOW+3600s>")

    def test_setup_times_kept(self):
        self.assertEqual(self.mask("1800000002 1800003601", keep={"1800003601"}), "<NOW> 1800003601")

    def test_setup_times_of_every_pristine_file(self):
        # Printed by a command that changes no file (`wp option list`).
        with tempfile.TemporaryDirectory() as d:
            work = types.SimpleNamespace(pristine=Path(d), setup_times=None, setup_text="at 1815552121")
            with contextlib.closing(sqlite3.connect(work.pristine / "db")) as con:
                con.execute("CREATE TABLE o (v)")
                con.execute("INSERT INTO o VALUES (1815552120)")
                con.commit()
            (work.pristine / "log").write_text("at 2027-01-15 09:00:02\n")
            (work.pristine / "dir").mkdir()
            work.pindex = {Path(n): (work.pristine / n).lstat() for n in ("db", "log", "dir")}
            keep = console.all_setup_times(work, self.MASKS)
        self.assertEqual(keep, {"1815552120", "1815552121", "2027-01-15 09:00:02"})
        # 180 days after setup, two minutes into the battery.
        window = (1_800_000_120.0, 1_800_000_121.0)
        self.assertEqual(self.mask("1815552120", window), "<NOW+15552000s>")
        self.assertEqual(self.mask("1815552120", window, keep), "1815552120")

    def test_other_times_kept(self):
        # Not of the run (away, past the short-TTL range, but not by whole
        # minutes), before it, and
        # beyond the horizon.
        self.assertEqual(self.mask("1800000333 1800086430 1799913601 1799000000 1899999960"),
                         "1800000333 1800086430 1799913601 1799000000 1899999960")
        self.assertEqual(self.mask("2026-01-01 00:00:00"), "2026-01-01 00:00:00")

    def test_without_a_window_nothing_is_masked(self):
        self.assertEqual(self.mask("1800000002", None), "1800000002")


class Blobs(unittest.TestCase):
    def test_text_is_readable(self):
        got = console.readable_blobs("VALUES(1,X'733a323a2241220a00',X'ff00',X'');")
        self.assertEqual(got, "VALUES(1,X's:2:\"A\"\\n\\x00',X'ff00',X'');")


class Retries(unittest.TestCase):
    def compare(self, php, cand):
        runs, waits = {"php": iter(php), "candidate": iter(cand)}, []
        got = console.compare(lambda w: next(runs[w]), lambda a, b: a == b, 2, lambda: waits.append(1))
        return got, len(waits)

    def test_same_at_once(self):
        self.assertEqual(self.compare("a", "a"), (("a", "a", 0, None), 0))

    def test_a_tick_in_one_run(self):
        self.assertEqual(self.compare("ba", "aa"), (("a", "a", 1, ("b", "a")), 2))

    def test_a_real_difference_stays(self):
        # Reported with the first pair, after every retry.
        self.assertEqual(self.compare("abc", "xyz"), (("a", "x", 0, None), 4))


class Versions(unittest.TestCase):
    GAP = VersionGap("8.5.14", "8.5.12")

    def test_only_the_version(self):
        self.assertTrue(self.GAP.only("PHP 8.5.14 (cli)\n", "PHP 8.5.12 (cli)\n"))
        self.assertTrue(self.GAP.only({"code": 0, "files": {"a": [b"v=\xff8.5.14."]}}, {"code": 0, "files": {"a": [b"v=\xff8.5.12."]}}))
        # Both texts name 8.5.12 for another reason: it stays compared.
        self.assertTrue(self.GAP.only("since 8.5.12, on 8.5.14", "since 8.5.12, on 8.5.12"))

    def test_anything_else_differs(self):
        for a, b in [
            ("PHP 8.5.14 x", "PHP 8.5.12 y"),
            ("8.5.14", "8.5.13"),
            ("8.5.12", "8.5.14"),  # each with the other's version
            ("8.5.14 8.5.14", "8.5.12"),
            ("lib 8.5.140", "lib 8.5.120"),
            ("lib 1.8.5.14", "lib 1.8.5.12"),
            ("lib 8.5.14.1", "lib 8.5.12.1"),
            ("80514", "80512"),
            ({"code": 0, "stdout": "8.5.14"}, {"code": 1, "stdout": "8.5.12"}),
        ]:
            self.assertFalse(self.GAP.only(a, b), (a, b))

    def test_closed_gap_masks_nothing(self):
        for php, rhp in [("8.5.14", "8.5.14"), ("8.6.1", "8.5.14"), (None, "8.5.14")]:
            gap = VersionGap(php, rhp)
            self.assertFalse(gap.only("PHP 8.6.1", "PHP 8.5.14"), (php, rhp))
            self.assertEqual(gap.report(), "")

    def test_report(self):
        gap = VersionGap("8.5.14", "8.5.12")
        self.assertEqual(gap.report(), "")
        self.assertIn("8.5.14 / 8.5.12", gap.note())
        self.assertIn("1 result(s) differ only in PHP_VERSION", gap.report())


class MysqlWire(unittest.TestCase):
    """The lines of `@wire` (mysql_apps.py)."""

    def test_login_has_no_scramble(self):
        p = struct.pack("<IIB", 0x1BA28D, 0xC0000000, 45) + bytes(23) + b"rhp_app\0" + b"\x05\1\2\3\4\5" + b"db\0plugin\0"
        line = mysql_apps.describe_login(p)
        self.assertEqual(line, "LOGIN cap=001ba28d max=3221225472 charset=45 user=rhp_app auth=5 bytes, rest=b'db\\x00plugin\\x00'")

    def test_change_user_has_no_scramble(self):
        self.assertEqual(mysql_apps.describe(b"\x11me\0\x03abcdb\0"), "CHANGE_USER me\\0<SCRAMBLE 3>db\\0")

    def test_epochs(self):
        now = int(time.time())
        for t, masked in ((now, True), (now + 3652 * 86400, True), (now - 3 * 86400, False), (7, False)):
            got = mysql_apps.mask_epochs(b"x" + struct.pack("<Q", t) + b"y")
            self.assertEqual(got == b"x<EPOCH>y", masked, t)

    def test_commands(self):
        self.assertEqual(mysql_apps.describe(b"\x03SELECT 1"), "QUERY SELECT 1")
        self.assertEqual(mysql_apps.describe(b"\x19\1\0\0\0"), "STMT_CLOSE \x01\\0\\0\\0")


class Memory(unittest.TestCase):
    def test_limit(self):
        self.assertEqual(memory.limit("row", 100), 100 + memory.FLOOR)
        self.assertEqual(memory.limit("row", 10000), 20000)
        self.assertEqual(memory.limit("row", -7000), memory.FLOOR)
        self.assertEqual(memory.limit("cycle", 100), 100 + memory.COLLECTED_FLOOR)

    def check(self, *sizes):
        sizes = iter(sizes)
        with contextlib.redirect_stdout(None):
            return memory.check("row", lambda _: next(sizes), "php", "rhp")

    def test_a_leak_stays_over(self):
        self.assertFalse(self.check(30, 44000, 30, 44000, 30, 44000))

    def test_noise_is_measured_again(self):
        self.assertTrue(self.check(30, 9000, 30, 40))

    def test_64_bytes_a_round_are_over_the_limit(self):
        for row in ("exception", *memory.COLLECTED):
            leaked = memory.rounds_of(row, memory.ROUNDS) * 64 // 1024
            self.assertGreater(leaked, memory.limit(row, 0), row)

    def test_the_warm_up_fills_the_cycle_collectors_buffer(self):
        for row in memory.COLLECTED:
            self.assertGreater(memory.rounds_of(row, memory.ROUNDS) // 5, 10000)


class Matrix(unittest.TestCase):
    APPS = [
        {"name": "small"},
        {"name": "big", "pr_passes": ["server"], "pr_console": False},
        {"name": "huge", "nightly": True},
    ]

    def test_pull_requests(self):
        got = [(e["app"], e["passes"], e["console"]) for e in apps.matrix(self.APPS, False)]
        self.assertEqual(got, [("small", "--pass default", True), ("big", "--pass server", False)])

    def test_nightly(self):
        got = [(e["app"], e["passes"], e["console"]) for e in apps.matrix(self.APPS, True)]
        self.assertEqual(got, [("small", "", True), ("big", "", True), ("huge", "", True)])


if __name__ == "__main__":
    unittest.main()
