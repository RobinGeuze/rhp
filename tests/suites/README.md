# Framework test suites

The frameworks' own PHPUnit suites, run under php and under rhp and compared
per test: a regression net of thousands of tests that exercise the code the
fixture apps (tests/apps) run. `suites.py` drives them from `suites.toml`;
the nightly workflow `suites-nightly.yml` runs every suite.

| suite | what runs | version | parts |
|-------|-----------|---------|-------|
| `laravel-13` | laravel/framework's `tests/` (clone at the tag, its own dev deps) | 13.39.0 | one per `tests/<dir>` |
| `symfony-7.4` | the `Tests/` of 20 Symfony components, installed from source | 7.4.x as the `symfony-7.4` fixture locks them | one per component |
| `wordpress-7.2` | wordpress-develop's PHPUnit suite on SQLite (PHPUnit 9.6) | 7.2 | groups that belong together |
| `symfony-8.1` | the `Tests/` of 36 components `symfony-7.4` does not run (Form, Validator, Serializer, Messenger, DomCrawler, HtmlSanitizer, Tui, ...) | 8.1.15 | one per component |
| `twig-3`, `php-parser-5`, `uuid-4`, `dompdf-3`, `psr7-2`, `guzzle-7`, `monolog-3`, `phpmyadmin-5.2` | the library's own suite, from a clone at the tag | in `suites.toml` | one, `all` |
| `carbon-3`, `doctrine-dbal-4`, `doctrine-orm-3` | the same (Doctrine on SQLite in memory) | in `suites.toml` | one, `all` |
| `doctrine-dbal-4-mysql`, `doctrine-orm-3-mysql` | the same clones on a MySQL server | as their `base` | `pdo_mysql` and `mysqli` |
| `doctrine-dbal-4-pgsql` | the same clone on a PostgreSQL server | as its `base` | `pdo_pgsql` and `pgsql` |
| `phpspreadsheet-5` | the same | 5.13.0 | one, `all` |

## What is committed

Per suite, in `tests/suites/<suite>/`:

- `composer.lock`: every dependency pinned. For `laravel-13` it is resolved
  from the clone's own `composer.json` (dev deps included; the framework
  allows Symfony 7.4 or 8, and resolves to 8.1). `symfony-7.4` and
  `wordpress-7.2` have their own `composer.json`: the components with
  `preferred-install: source`, so each `vendor/symfony/<component>/` keeps
  its `Tests/` and `phpunit.xml.dist` (dist archives leave them out); and
  for WordPress only PHPUnit 9.6 and the polyfills (it replaces the clone's
  `composer.json`, whose other dev deps are linters). For the libraries it is
  resolved from the clone's `composer.json` with the `require_dev` of
  `suites.toml` instead of its own (which brings linters).
- `wp-tests-config.php` (WordPress): the test configuration, rhp's own. The
  database is the SQLite Database Integration drop-in, the same plugin
  build as the fixture app, in `var/database/` (emptied before each part).
  `WP_PHP_BINARY`, which the bootstrap runs `includes/install.php` with, is
  the engine under test.
- `known-passing.txt`: the tests that pass under php and rhp, one
  `Class::test` per line, sorted (data sets included: `Class::test with data set #0`);
  a `.phpt` test of a suite is `phpt::<its path in the work dir>`.
- `flaky.txt` (when needed): tests whose outcome under php varies between
  runs; every comparison leaves them out.
- `not-run.txt` (when needed): tests php runs and rhp is known not to run,
  each group under a comment with the reason.

Nothing of the frameworks is committed: the clones, `vendor/` and the
downloads live in `tests/suites/work/` (`$RHP_SUITES_DIR`), git-ignored.

## Running

```sh
cargo build --release -p rhp-cli
python3 tests/suites/suites.py setup laravel-13       # clone, composer install, setup
python3 tests/suites/suites.py run laravel-13 --engine php --out /tmp/suites
python3 tests/suites/suites.py run laravel-13 --engine rhp --out /tmp/suites
python3 tests/suites/suites.py compare laravel-13 --out /tmp/suites --ref php --cand rhp --check-known
python3 tests/suites/suites.py run laravel-13 --engine rhp --out /tmp/suites --part Support   # one part
python3 tests/suites/suites.py run libraries --engine php --out /tmp/suites   # every suite of a job
```

The suites with a `mysql` table need a server: `RHP_MYSQL_HOST`, `_PORT` and
`_PASSWORD` (root's) say where, as for `tests/apps/mysql_apps.py`. They drop
and create the databases `rhp_suite_*`. Without a server the run fails.
Those with a `pgsql` table take `RHP_PGSQL_HOST`, `_PORT`, `_USER` (a
superuser, default `postgres`) and `_PASSWORD`; the port has no default, so
that no run drops databases on a server that happens to listen on 5432.

Write lists with network access: some listed tests need it (phpMyAdmin's
`HttpRequestTest` and `GitTest` and PhpSpreadsheet's image tests fetch from a
server, Laravel's email rule asks
the DNS).

- Each part is one PHPUnit process, run with a fixed environment (`HOME` and
  `TMPDIR` under the output dir, `TZ=UTC`, `LANG=LC_ALL=C`, `COLUMNS=120`,
  `NO_COLOR=1`, `TERM=dumb`, `PHPRC=tests/suites/php.ini`: both engines
  read the same php.ini, not the machine's), the part's timeout, and
  `--log-teamcity`/`--log-junit`. Outcomes are read from the TeamCity log,
  which PHPUnit writes as tests finish, so when the engine dies only the
  rest of that part is lost; the test that was running counts as `crash`.
- Outcomes: `pass`, `fail` (failure or error), `skip` (skipped or
  incomplete), `crash`. A test run by two parts (WordPress groups overlap)
  keeps the worse outcome. Where the parts are database drivers (the suites
  with a `mysql` or `pgsql` table) a test counts for each driver, as
  `mysqli: Class::test`: some run with one driver only.
- `compare`: a test passes when it passed in every `--ref` run and in the
  `--cand` run. `--check-known` exits 1 when a listed test that php passes
  doesn't pass under rhp; a listed test php doesn't pass either is reported
  only. The report groups the tests php passes and rhp doesn't by the first
  line of rhp's message (or the part's crash/timeout): the roadmap.
- A test that php runs and rhp does not run fails `--check-known` too, on the
  list or not: it left no trace in rhp's log, or rhp skips it where php
  passes it. Without this rule a class that rhp drops from the suite only
  makes the suite smaller. Put it in `not-run.txt` when the reason is known;
  a line there whose test runs again is reported. A part in which php itself
  runs no test fails as well.
- It also fails when a comparison could not see everything. A part that php
  did not run to its end (timeout, signal, exit code 255, a test that never
  finished) checks nothing after that point. A part in which rhp's process
  ends that way is a failure even when every test passed: it died in shutdown.
  And warnings, notices, deprecations and risky tests do not change a test's
  outcome, so the counts on PHPUnit's last line are compared per part: rhp may
  not have more than php, and fewer only in a part where it lost a test.
- `--write-known` rewrites the list (keep each list in step with what rhp
  passes, like the phpt ratchet: drop a line only with a stated reason); after
  a run of some parts, the lines of the others stay.
  With several `--ref` runs, `--write-flaky` adds the tests whose outcome
  varied to `flaky.txt`. A test missing from a run (its part crashed or
  timed out) is reported as missing, not flaky: it isn't passing that time,
  and doesn't go to `flaky.txt`.
- Self-check: three php runs (`--engine php --label php`, `php2`, `php3`)
  compared with `--ref php --ref php2 --cand php3` must leave no unstable
  test outside `flaky.txt`. The nightly's `php_runs` input does the same.

## The nightly

One release build, then a job per suite. Small libraries share a job (`job`
in `suites.toml`) and WordPress is split over four (`[suite.jobs]`): keep a
job below 30 minutes. `suites.py matrix` prints the jobs, and every command
takes a job's name where it takes a suite's. Each job: setup (the work dir is
cached on the manifest and lock), a php run, an rhp run, then `compare
--check-known`. It fails on regressions and on tests rhp did not run; the
job summary lists the counts, the newly passing tests and the failure
clusters, and the artifact has every log plus `passing/<suite>.txt`, the
lists to commit. The first lists (2026-11-08) come from a local macOS run: two php
runs (no test unstable) and one rhp run of app-wave3. A test that fails only
on Linux shows up as a nightly regression; take it off the list with the
reason in the commit.

PR CI runs only the runner's own tests (`test_suites.py`).

## Adding a suite or a part

Add a `[[suite]]` (see the comments in `suites.toml`) or a part, resolve the
lock with `suites.py lock SUITE` (it clones, applies `require_dev`, resolves
and copies the lock here), run it under php two or three times and under rhp,
write `known-passing.txt` with `compare --write-known`, and run `python3 -m unittest discover -s tests/suites -p 'test_*.py'`.
