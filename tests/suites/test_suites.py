"""Unit tests of suites.py: the TeamCity reader and the comparison.

    python3 -m unittest discover -s tests/suites -p 'test_*.py'
"""

import contextlib
import io
import json
import sys
import tempfile
import unittest
import unittest.mock
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import suites  # noqa: E402

LOC = "php_qn:///w/tests/CalcTest.php::\\Tests\\CalcTest"

# What PHPUnit 13 writes (tests/apps/tools' phpunit fixture), trimmed.
LOG = f"""PHPUnit 13.4.6 by Sebastian Bergmann and contributors.

##teamcity[testCount count='7' flowId='42']
##teamcity[testSuiteStarted name='unit' flowId='42']
##teamcity[testSuiteStarted name='Tests\\CalcTest' locationHint='{LOC}' flowId='42']
##teamcity[testStarted name='testAdd' locationHint='{LOC}::testAdd' flowId='42']
##teamcity[testFinished name='testAdd' duration='1' flowId='42']
##teamcity[testSuiteStarted name='testDivide' locationHint='{LOC}::testDivide' flowId='42']
##teamcity[testStarted name='testDivide with data set "it|'s"' locationHint='{LOC}::testDivide with data set "it|'s"' flowId='42']
##teamcity[testFinished name='testDivide with data set "it|'s"' duration='1' flowId='42']
##teamcity[testStarted name='testDivide with data set #1' locationHint='{LOC}::testDivide with data set #1' flowId='42']
##teamcity[testFailed name='testDivide with data set #1' message='Failed asserting that 2 is identical to 3.|n' details=' /w/tests/CalcTest.php:20|n' flowId='42']
##teamcity[testFinished name='testDivide with data set #1' duration='1' flowId='42']
##teamcity[testSuiteFinished name='testDivide' flowId='42']
##teamcity[testStarted name='testSkipped' locationHint='{LOC}::testSkipped' flowId='42']
##teamcity[testIgnored name='testSkipped' message='needs redis' flowId='42']
##teamcity[testFinished name='testSkipped' duration='0' flowId='42']
##teamcity[testIgnored name='testNeverStarted' message='requires PHP 9' flowId='42']
##teamcity[testStarted name='testError' locationHint='{LOC}::testError' flowId='42']
##teamcity[testFailed name='testError' message='Error: Call to undefined function foo()' details='' flowId='42']
##teamcity[testFinished name='testError' duration='0' flowId='42']
##teamcity[testStarted name='testDies' locationHint='{LOC}::testDies' flowId='42']
"""


class TeamCity(unittest.TestCase):
    def test_data_sets_named_after_files_are_relative(self):
        name = 'testParse with data set "%s/test/a.test#0"'
        for n in (name % "/w/lib", name % "w/lib", name % "/w/lib" + " (/w/lib/b)"):
            self.assertEqual(suites.relative(n, "/w/lib").split(" (")[0], 'testParse with data set "test/a.test#0"')
        self.assertEqual(suites.relative("testOne", None), "testOne")

    def test_outcomes(self):
        t = suites.parse_teamcity(LOG)
        self.assertEqual(
            t,
            {
                "Tests\\CalcTest::testAdd": ("pass", ""),
                "Tests\\CalcTest::testDivide with data set \"it's\"": ("pass", ""),
                "Tests\\CalcTest::testDivide with data set #1": ("fail", "Failed asserting that 2 is identical to 3.\n"),
                "Tests\\CalcTest::testSkipped": ("skip", "needs redis"),
                "Tests\\CalcTest::testNeverStarted": ("skip", "requires PHP 9"),
                "Tests\\CalcTest::testError": ("fail", "Error: Call to undefined function foo()"),
                "Tests\\CalcTest::testDies": ("crash", "started, never finished"),
            },
        )

    def test_worst_outcome_wins(self):
        start = f"##teamcity[testStarted name='t' locationHint='{LOC}::t' flowId='1']\n"
        fin = "##teamcity[testFinished name='t' flowId='1']\n"
        fail = "##teamcity[testFailed name='t' message='no' flowId='1']\n"
        log = start + fin + start + fail + fin + start + fin
        self.assertEqual(suites.parse_teamcity(log), {"Tests\\CalcTest::t": ("fail", "no")})

    def test_phpt_is_relative_to_the_work_dir(self):
        with tempfile.TemporaryDirectory() as d:
            real = str(Path(d).resolve())
            log = "".join(
                f"##teamcity[test{ev} name='{base}/vendor/x/Tests/a{i}.phpt' flowId='1']\n"
                for i, base in enumerate((d, real)) for ev in ("Started", "Finished"))
            log += "##teamcity[testStarted name='/elsewhere/b.phpt' flowId='1']\n##teamcity[testFinished name='/elsewhere/b.phpt' flowId='1']\n"
            self.assertEqual(suites.parse_teamcity(log, d), {
                "phpt::vendor/x/Tests/a0.phpt": ("pass", ""),
                "phpt::vendor/x/Tests/a1.phpt": ("pass", ""),
                "?::/elsewhere/b.phpt": ("pass", ""),
            })

    def test_only_a_newline_ends_a_line(self):
        for ch in "\x0b\x0c\x1c\x1d\x1e\x85\u2028\u2029":
            n = f't with data set "{ch}"'
            log = (f"##teamcity[testStarted name='{n}' locationHint='{LOC}::{n}' flowId='1']\n"
                   f"##teamcity[testFailed name='{n}' message='a{ch}b' flowId='1']\n"
                   f"##teamcity[testFinished name='{n}' flowId='1']\n")
            self.assertEqual(suites.parse_teamcity(log), {f"Tests\\CalcTest::{n}": ("fail", f"a{ch}b")})

    def test_issues(self):
        for log, want in (
            ("x\nOK (1 test, 1 assertion)\n", {}),
            ("OK, but there were issues!\nTests: 2, Assertions: 3, Warnings: 1, PHPUnit Deprecations: 4, Skipped: 1.\n",
             {"Warnings": 1, "PHPUnit Deprecations": 4}),
            ("\x1b[30;43mTests: 5\x1b[0m\x1b[30;43m, Assertions: 6\x1b[0m\x1b[30;43m, Risky: 2\x1b[0m\x1b[30;43m.\x1b[0m\n", {"Risky": 2}),
            ("PHP Fatal error: x\n", None),
        ):
            self.assertEqual(suites.parse_issues(log), want)

    def test_unescape(self):
        self.assertEqual(suites.tc_unescape("a|'b|nc|||[d|]|0x00e9"), "a'b\nc|[d]é")


def results(parts):
    return {"parts": {p: {"exit": e, "timeout": False, "tail": ["Segmentation fault"], "tests": t} for p, (e, t) in parts.items()}}


class Compare(unittest.TestCase):
    def test_ratchet(self):
        php = results({"A": (1, {"a": ["pass", ""], "b": ["pass", ""], "c": ["fail", "x"], "d": ["pass", ""]}),
                       "B": (0, {"e": ["pass", ""], "f": ["pass", ""]})})
        php2 = results({"A": (1, {"a": ["pass", ""], "b": ["pass", ""], "c": ["fail", "x"], "d": ["fail", "y"]}),
                        "B": (0, {"e": ["pass", ""], "f": ["pass", ""]})})
        rhp = results({"A": (139, {"a": ["pass", ""], "b": ["fail", "Error: nope #12"], "c": ["fail", "x"], "d": ["pass", ""]})})
        c = suites.compare("s", [php, php2], rhp, known=["a", "b", "c", "e"], flaky=[])
        self.assertEqual(c["passing"], ["a"])
        self.assertEqual(c["unstable"], ["d"])
        self.assertEqual(c["regressions"], ["b", "e"])
        self.assertEqual(c["env"], ["c"])
        self.assertEqual(c["new"], [])
        self.assertEqual(dict(c["reasons"]), {"fail: Error: nope #N": 1, "part B not run": 2})

    def test_missing_from_a_run_is_not_flaky(self):
        # Part B died in the second php run: its tests are incomplete, not unstable.
        php = results({"A": (0, {"a": ["pass", ""]}), "B": (0, {"b": ["pass", ""], "c": ["fail", "x"]})})
        php2 = results({"A": (0, {"a": ["pass", ""]}), "B": (139, {"c": ["fail", "x"]})})
        php3 = results({"A": (0, {"a": ["fail", "z"]}), "B": (0, {"b": ["pass", ""], "c": ["fail", "x"]})})
        rhp = results({"A": (0, {"a": ["pass", ""]}), "B": (0, {"b": ["pass", ""], "c": ["pass", ""]})})
        c = suites.compare("s", [php, php2, php3], rhp, known=["b"], flaky=[])
        self.assertEqual(c["unstable"], ["a"])
        self.assertEqual(c["incomplete"], ["b"])
        self.assertEqual((c["passing"], c["regressions"], c["env"]), ([], [], []))

    def test_what_php_runs_and_rhp_does_not(self):
        # rhp lost a whole test class (`gone`: its @group was not read) and
        # skips a test: the run ends well, no listed test fails. Not good.
        php = results({"A": (0, {"a": ["pass", ""], "gone": ["pass", ""], "gone2": ["fail", "x"], "soap": ["pass", ""],
                                 "s": ["pass", ""], "pg": ["skip", "no pgsql"], "random 17": ["pass", ""]})})
        rhp = results({"A": (0, {"a": ["pass", ""], "soap": ["skip", "no soap"], "s": ["skip", "?"], "random 4": ["pass", ""]})})
        c = suites.compare("s", [php], rhp, known=["a"], flaky=["random 17"], not_run=["soap", "a"])
        self.assertEqual(c["regressions"], [])
        self.assertEqual(c["not_run"], ["gone", "gone2", "s"])
        self.assertEqual((c["excused"], c["stale"]), (["soap"], ["a"]))
        # Only some php runs know the test: incomplete, not lost.
        php2 = results({"A": (0, {"a": ["pass", ""], "s": ["pass", ""], "soap": ["pass", ""]})})
        self.assertEqual(suites.compare("s", [php, php2], rhp, known=[], flaky=[], not_run=["soap"])["not_run"], ["s"])

    def test_not_run_fails_the_check(self):
        with tempfile.TemporaryDirectory() as d:
            s = {"name": "none-such", "title": "t", "version": "1", "parts": ["A"]}
            for label, tests in (("php", {"a": ["pass", ""], "b": ["pass", ""]}), ("rhp", {"a": ["pass", ""]}), ("same", {"a": ["pass", ""], "b": ["pass", ""]})):
                p = Path(d) / "none-such" / label
                p.mkdir(parents=True)
                (p / "results.json").write_text(json.dumps(results({"A": (0, tests)})))
            with contextlib.redirect_stdout(io.StringIO()) as out:
                self.assertEqual(suites.cmd_compare(s, ["php"], "rhp", d, True, None, False, None, 5), 1)
                self.assertIn("NOT RUN:\n    b\n", out.getvalue())
                self.assertEqual(suites.cmd_compare(s, ["php"], "same", d, True, None, False, None, 5), 0)
                # php itself ran nothing: nothing was checked.
                (Path(d) / "none-such" / "php" / "results.json").write_text(json.dumps(results({"A": (255, {})})))
                self.assertEqual(suites.cmd_compare(s, ["php"], "same", d, True, None, False, None, 5), 1)

    def check(self, php, rhp, known=(), **suite):
        """(exit code, report) of `compare --check-known`."""
        with tempfile.TemporaryDirectory() as d:
            s = {"name": "x", "title": "t", "version": "1", "parts": ["A", "B"], **suite}
            (Path(d) / "x").mkdir()
            suites.write_list(Path(d) / "x" / "known-passing.txt", "", known)
            for label, res in (("php", php), ("rhp", rhp)):
                p = Path(d) / "out" / "x" / label
                p.mkdir(parents=True)
                (p / "results.json").write_text(json.dumps(res))
            with unittest.mock.patch.object(suites, "HERE", Path(d)), contextlib.redirect_stdout(io.StringIO()) as out:
                return suites.cmd_compare(s, ["php"], "rhp", f"{d}/out", True, None, False, None, 5), out.getvalue()

    def test_a_process_that_stops_fails_the_check(self):
        ok = results({"A": (0, {"a": ["pass", ""]})})
        self.assertEqual(self.check(ok, ok)[0], 0)
        # PHPUnit's own failure codes are no reason.
        self.assertEqual(self.check(results({"A": (2, {"a": ["pass", ""]})}), ok)[0], 0)
        late = results({"A": (0, {"a": ["pass", ""], "b": ["fail", "m"]})})
        for code in (255, -9, 139):
            # php died after `a`: the known `b` was not checked.
            rc, out = self.check(results({"A": (code, {"a": ["pass", ""]})}), late, ["a", "b"])
            self.assertEqual(rc, 1)
            self.assertIn(f"php DID NOT FINISH part A: exited {code}\n", out)
            # rhp died after the last test.
            rc, out = self.check(ok, results({"A": (code, {"a": ["pass", ""]})}), ["a"])
            self.assertEqual(rc, 1)
            self.assertIn(f"rhp DID NOT FINISH part A: exited {code}\n", out)
        slow = results({"A": (-9, {"a": ["pass", ""]})})
        slow["parts"]["A"]["timeout"] = True
        self.assertIn("php DID NOT FINISH part A: timeout\n", self.check(slow, ok)[1])
        self.assertEqual(self.check(results({"A": (0, {"a": ["crash", ""]})}), ok)[0], 1)

    def test_issues_of_one_engine_fail_the_check(self):
        def run(issues, **tests):
            r = results({"A": (0, {"a": ["pass", ""], **tests})})
            r["parts"]["A"]["issues"] = issues
            return r
        rc, out = self.check(run({}), run({"Warnings": 1, "Deprecations": 2}))
        self.assertEqual(rc, 1)
        self.assertIn("OTHER ISSUES in part A: Warnings 0 under php, 1 under rhp, Deprecations 0 under php, 2 under rhp\n", out)
        self.assertEqual(self.check(run({"Warnings": 1}), run({}))[0], 1)
        # A lost test can take its warnings with it, but adds none.
        p, f = {"b": ["pass", ""]}, {"b": ["fail", "x"]}
        rc, out = self.check(run({"Warnings": 1}, **p), run({}, **f))
        self.assertEqual(rc, 0)
        self.assertIn("fewer issues (tests were lost) in part A", out)
        self.assertEqual(self.check(run({}, **p), run({"Warnings": 1}, **f))[0], 1)

    def test_each_driver_counts(self):
        # `my` runs only with mysqli: skipped with the other driver.
        php = results({"pdo": (0, {"a": ["pass", ""], "my": ["skip", ""]}), "mysqli": (0, {"a": ["pass", ""], "my": ["pass", ""]})})
        rhp = results({"pdo": (0, {"a": ["pass", ""], "my": ["skip", ""]}), "mysqli": (1, {"a": ["pass", ""], "my": ["fail", "x"]})})
        known = ["mysqli: a", "mysqli: my", "pdo: a"]
        s = {"parts": ["pdo", "mysqli"], "mysql": {}}
        rc, out = self.check(php, rhp, known, **s)
        self.assertEqual(rc, 1)
        self.assertIn("REGRESSION:\n    mysqli: my\n", out)
        self.assertEqual(self.check(php, php, known, **s)[0], 0)

    def test_partial_run_keeps_the_other_lines(self):
        with tempfile.TemporaryDirectory() as d:
            s = {"name": "x", "title": "t", "version": "1", "parts": ["A", "B"]}
            (Path(d) / "x").mkdir()
            (Path(d) / "x" / "known-passing.txt").write_text("a\nold\nb\n")
            for label in ("php", "rhp"):
                p = Path(d) / "out" / "x" / label
                p.mkdir(parents=True)
                t = {"a": ["pass", ""], "old": ["pass" if label == "php" else "fail", ""]}
                (p / "results.json").write_text(json.dumps(results({"A": (0, t)})))
            with unittest.mock.patch.object(suites, "HERE", Path(d)), contextlib.redirect_stdout(io.StringIO()):
                suites.cmd_compare(s, ["php"], "rhp", f"{d}/out", False, "", False, None, 5)
            # `b` belongs to part B, which did not run; `old` ran and failed.
            self.assertEqual(suites.read_list(Path(d) / "x" / "known-passing.txt"), ["a", "b"])

    def test_flaky_left_out(self):
        php = results({"A": (0, {"a": ["pass", ""], "b": ["pass", ""]})})
        rhp = results({"A": (0, {"a": ["pass", ""]})})
        c = suites.compare("s", [php], rhp, known=["b"], flaky=["b"])
        self.assertEqual((c["passing"], c["regressions"], c["env"]), (["a"], [], []))
        self.assertEqual(c["new"], ["a"])

    def test_list_roundtrip(self):
        with tempfile.TemporaryDirectory() as d:
            p = Path(d) / "known.txt"
            keys = ["B::t", "A::t with data set \"x\\ny\"", suites.list_key("A::t2 with data set \"a\nb\""),
                    "C::t with data set \"\u2028\x0c\""]
            suites.write_list(p, suites.LIST_HEADER, keys)
            self.assertEqual(suites.read_list(p), sorted(keys))
            self.assertNotIn("a\nb", p.read_text())


class Manifest(unittest.TestCase):
    def test_lists_hold_no_absolute_path(self):
        for s in suites.load():
            for f in ("known-passing.txt", "flaky.txt"):
                keys = suites.read_list(suites.HERE / s["name"] / f)
                self.assertEqual([k for k in keys if k.startswith("?::/")], [], s["name"])
                if suites.server_of(s) is not None:  # `<driver>: Class::test`
                    self.assertEqual([k for k in keys if k.split(": ")[0] not in s["parts"]], [], s["name"])

    def test_suites_are_well_formed(self):
        for s in suites.load():
            for k in ("name", "title", "version", "phpunit", "parts"):
                self.assertIn(k, s, s["name"])
            if suites.server_of(s) is not None:
                self.assertIn("{part}", suites.server_of(s)["config"])
            elif s["parts"] != ["all"]:
                self.assertIn("{part}", s["part_args"])
            for part in (p for ps in s.get("jobs", {}).values() for p in ps):
                self.assertIn(part, s["parts"], s["name"])
            self.assertTrue((suites.HERE / s["name"] / "known-passing.txt").is_file() or "off" in s, s["name"])
            d = suites.HERE / s.get("base", s["name"])
            for f in s.get("overlay", []):
                self.assertTrue((d / f).is_file(), f"{s['name']}: overlay {f} missing")
            self.assertTrue((d / "composer.lock").is_file(), s["name"])
            if "git" in s:
                self.assertRegex(s["git"]["commit"], r"^[0-9a-f]{40}$")

    def test_jobs(self):
        a = {"name": "a", "parts": ["1", "2", "3"], "jobs": {"a-3": ["3"]}}
        b, c = {"name": "b", "parts": ["all"], "job": "small"}, {"name": "c", "parts": ["all"], "job": "small"}
        off = {"name": "off", "parts": ["all"], "off": "too slow"}
        l = [a, b, c, off]
        self.assertEqual(suites.jobs(l), {"a": [(a, ["1", "2"])], "a-3": [(a, ["3"])], "small": [(b, ["all"]), (c, ["all"])]})
        self.assertEqual(suites.targets(l, "small"), [(b, ["all"]), (c, ["all"])])
        self.assertEqual(suites.targets(l, "b"), [(b, ["all"])])
        self.assertEqual(suites.targets(l, "off"), [(off, ["all"])])

    def test_every_suite_runs_in_exactly_one_job(self):
        l = suites.load()
        ran = [(s["name"], p) for ts in suites.jobs(l).values() for s, ps in ts for p in ps]
        self.assertEqual(sorted(ran), sorted((s["name"], p) for s in l if "off" not in s for p in s["parts"]))


if __name__ == "__main__":
    unittest.main()
