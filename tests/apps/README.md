# Framework fixture apps

Real, pinned framework applications that rhp is measured against: a
compile-only ratchet (`rhp-difftest lint`), the request diff
(`rhp-difftest app`: `rhp --cgi` against php-cgi) and the console battery
(`apps.py console`: `bin/console`, `artisan` and wp-cli under php and rhp).
The pinned dev tools (PHPUnit, PHPStan, Psalm, PHP-CS-Fixer, Rector) are
measured on their own fixture project by `tools.py`; see "Dev tools" below.
The frameworks' own PHPUnit suites run nightly from `tests/suites/`
(see its README).

| app           | framework                                   | notes                                   |
|---------------|---------------------------------------------|-----------------------------------------|
| `symfony-7.4` | `symfony/skeleton` 7.4 + `symfony/twig-bundle` and `symfony/mime`, all `symfony/*` at `7.4.*` | `APP_ENV=prod`, attribute routes in `src/Controller/{Hello,Wide}Controller.php` |
| `symfony-8.1` | `symfony/skeleton` 8.1 + `symfony/twig-bundle` and `symfony/mime`, all `symfony/*` at `8.1.*` | the `symfony-7.4` fixture (same `.env`, controller, templates and corpus) on Symfony 8 |
| `laravel-13`  | `laravel/laravel` 13, every `symfony/*` component pinned to `7.4.*` | `APP_ENV=production`, `APP_DEBUG=false`, file session/cache, sync queue, no database |
| `wordpress-7.2` | WordPress 7.2 (downloaded, not committed) + SQLite Database Integration 3.2.1 | SQLite database seeded by `setup.php`, pretty permalinks, cron and updates off; console: wp-cli 3.0.1 |
| `woocommerce-11.4` | WordPress + WooCommerce, ACF and Yoast SEO, the themes Storefront (classic) and Twenty Twenty-Five (block) | SQLite; products, cart, checkout to a placed order (Store API), order admin, reports |
| `laravel-ecosystem-13` | Laravel 13 + Livewire, Filament, Sanctum, Fortify, Telescope, Horizon, `spatie/laravel-permission`, Laravel Excel, dompdf | SQLite; sessions, cache and queue in the database |
| `drupal-11` | Drupal 11, drush 13 | SQLite; two languages, media, views, search; the console battery also installs the site under each engine |
| `mediawiki-1.47` | MediaWiki 1.47 (downloaded) with 24 of its bundled extensions and 4 skins | SQLite; its own wikitext parser, Parsoid, ResourceLoader (Less, JavaScript minifier) |

`apps.toml` is the manifest: one `[[app]]` entry per app with its docroot,
front controller, console entry, pinned downloads, install/setup commands,
the paths to lint and the smoke requests. `apps.py` drives everything from
it, and CI builds its job matrix from it, so the workflow never needs
editing for a new app.

## What is committed

`composer.json`, `composer.lock`, app code, config, templates and a committed
`.env` with fixed, **test-only** secrets (`APP_SECRET`, `APP_KEY`). These are
not secrets: they make cookies, CSRF tokens and signed values reproducible
between php and rhp. Never committed: `vendor/`, `var/`, `storage/` contents,
`bootstrap/cache/*.php`, `node_modules/`, `public/build/` (see `.gitignore`).

## Origin and licence

Most committed app files come from upstream skeletons, which are under the
MIT licence (its text is in the repository's LICENSE-MIT; only the copyright
line differs):

- `laravel-13`: the `laravel/laravel` 13 application skeleton (app code,
  config, routes, views such as `welcome.blade.php`), MIT as its
  `composer.json` and `README.md` state.
- `symfony-7.4` and `symfony-8.1`: `symfony/skeleton` 7.4 and 8.1 plus the
  files their Symfony Flex recipes add (`bin/console`, `config/`,
  `public/index.php`, ...), MIT, "Copyright (c) Fabien Potencier". Their
  `composer.json` says `"MIT"` like upstream's (Flex's create-project had set
  `"proprietary"`). `symfony-8.1` leaves out the skeleton's `AGENTS.md` and
  `.env.dev`, as `symfony-7.4` has no `.env.dev`.
- `mysql/symfony-8.1`: also the files of the recipes of Doctrine and
  Messenger (`config/packages/`, `config/bundles.php`), MIT.
- `wordpress-7.2`: no WordPress code is committed. WordPress itself and the
  SQLite Database Integration plugin are GPL-2.0-or-later, wp-cli is MIT;
  `apps.py setup` downloads all three (see "WordPress" below) into
  git-ignored paths. `wp-config.php` and `setup.php` are rhp's own, as
  THIRD-PARTY-NOTICES says.
- `woocommerce-11.4` and `mediawiki-1.47`: the same; the plugins, themes and
  MediaWiki are GPL, downloaded by `apps.py setup` and never committed.
- `laravel-ecosystem-13`: files of the `laravel/laravel` skeleton (MIT) and
  the ones `artisan` publishes for its packages (MIT).
- `drupal-11`: no Drupal code (GPL-2.0-or-later) is committed: composer
  installs it into git-ignored `web/` and `vendor/`. `composer.json` lists
  packages, and `setup.php`, `seed.php` and `settings.php` are rhp's own.

The fixture routes, controllers and templates, the request corpora and the
dev-tool fixture project (`tools/project`) are rhp's own.

## Running

```sh
python3 tests/apps/apps.py setup            # downloads, composer install --no-scripts, setup commands
python3 tests/apps/apps.py smoke            # console --version + routes under `php -S`
cargo build --release -p rhp-difftest
python3 tests/apps/apps.py lint             # rhp-difftest lint --check-known, per app
python3 tests/apps/apps.py lint laravel-13 --write-known   # regenerate one list
```

`composer install` always runs with `--no-scripts`: Laravel's post-install
scripts run `key:generate` and `migrate` (which needs sqlite), and Symfony's
run `cache:clear`. Whatever an app actually needs (`package:discover`,
`cache:warmup`) is listed under `setup` in the manifest and run with php.

## WordPress

`wordpress-7.2` has no `composer.json`. Its manifest entry pins three
downloads (`[[app.download]]`: URL, sha256, destination), which `apps.py
setup` fetches into `$RHP_APPS_CACHE` (default `~/.cache/rhp-apps`), checks
and unpacks:

- WordPress 7.2 from wordpress.org into `wordpress/` (the docroot). The
  sha256 was taken from the tarball whose sha1 matched wordpress.org's
  published one; the manifest records both.
- [SQLite Database Integration](https://wordpress.org/plugins/sqlite-database-integration/)
  3.2.1 into `wordpress/wp-content/plugins/`. wordpress.org publishes no
  checksum for plugin zips, so its sha256 is the one taken when it was
  pinned.
- wp-cli 3.0.1 (`wp-cli.phar`, the console; `wp-cli.yml` points it at
  `wordpress/`), checked against the sha256 published with the release.

Then `php setup.php` copies the plugin's `db.copy` to
`wordpress/wp-content/db.php` (the drop-in that makes `$wpdb` talk to
SQLite through PDO), deletes `var/database/` and installs with WordPress's
own `wp_install()`: title "rhp fixture", user `admin` / `rhp-fixture-password`
(`admin@example.com`, no mail sent), pretty permalinks `/%postname%/` with
the rewrite rules stored, the plugin activated, and every post, comment and
user dated `2026-01-01 12:00:00`. The default content is the corpus: the
"Hello world!" post, the "Sample Page" page and the comment.

`wp-config.php` sits one directory above `wordpress/`, where WordPress
looks for it. It keeps the database in `var/database/wordpress.sqlite`
(outside the docroot) in SQLite's DELETE journal mode rather than the
plugin's default WAL (a process that exits without closing the database
leaves `-wal`/`-shm` files, which the next request deletes, as setup did on
Linux), fixes the keys and salts (test-only), turns off
WP-Cron, updates and outgoing HTTP, and sets `WP_HOME`/`WP_SITEURL` to
`http://<HTTP_HOST>`, so the site never redirects to a canonical host
(`localhost` in the request diff, `127.0.0.1:<port>` under `smoke`).

Two harness rules exist for it. In the request diff, a path that names a
`.php` file under the docroot (`/wp-login.php`) runs that file, as a web
server's `location ~ \.php$` does; every other path runs the front
controller. `router = false` makes `smoke` start `php -S` without a router
script, which behaves the same. The corpus's `state` is `var/database`. The
first request after setup writes to it (the cron schedule with its
timestamps, the default widgets), so the corpus uses `warmup = "corpus"`
like Symfony's: one php-cgi pass, then both engines start from that
database, and a request that only reads leaves it as it was (the self-check
shows 0 files written). WordPress's nonces change
every 12 hours, so the one on the login page is a `token`. The comment POST
has `warmup = false`: posted in the warm-up too, it would be a duplicate.

`setup.php` also installs `mu-plugins/rhp-auth.php` (test only) into
`wordpress/wp-content/mu-plugins/`: a request with an `X-Rhp-User: <id>`
header is logged in as that user, through a pluggable
`wp_validate_auth_cookie()` that skips the session token. That makes the
wp-admin screens in the corpus deterministic; the real login (`login-ok`,
302 plus auth cookies) is in the corpus too. Its masks cover what WordPress
derives from the clock or random numbers: the `wp-settings-time` cookie, the
auth cookies' expiry, session token and HMAC, wpdb's `{<64 hex>}`
placeholder escape, wp-admin's clock (user settings, post lock, time-format
previews, Site Health's times, cron's "overdue by"), the embed secret and
share ids, `antispambot()`'s entity mix, `data-pw` and the comment
moderation hash; in the database dump, Unix times and session tokens. The
database is compared as `sqlite3 .dump` text (see `sqlite-dump` below), so
the harness needs the `sqlite3` command when a request writes to it.

The plugin needs `pdo_sqlite`. CI's setup-php installs `pdo` and
`pdo_sqlite` with its default extensions and its `-n` shims load them, as
php-cgi runs with `-n` in the request diff (Homebrew's php has both built
in); rhp has both built in.

## The larger applications

`woocommerce-11.4`, `laravel-ecosystem-13`, `drupal-11` and `mediawiki-1.47`
are whole applications rather than a framework's skeleton. Each `setup.php`
(Laravel: migrations and a seeder) installs and fills the application with
php, from scratch each time. The dates of the content are fixed; what the
application takes from the clock during a run is masked by `clock = true`
(below), and random numbers are fixed in the configuration where it allows
that (MediaWiki's `mt_srand()`, Laravel's lotteries).

- Their corpora walk through forms as a browser does: a request takes the
  nonce, token or id it needs from an earlier response with `{grab:NAME}`.
- Pull requests run only their `server` pass (`pr_passes`) and not their
  console battery (`pr_console = false`); the nightly runs everything.
- Drupal's `site-install` and MediaWiki's `install` commands install the
  application under each engine; the whole databases are compared.
- MediaWiki is the "another widely used application" next to the three:
  unlike phpMyAdmin it runs on SQLite, and its parser, diff engine, Less
  compiler and minifier are code that no other fixture has.

## The lint ratchet

`rhp-difftest lint <dir>...` parses and compiles every `.php` file the way
rhp compiles an included file, and lists the files it refuses (parse error,
unsupported construct, compile error, compiler panic) with the reason and a
summary by reason. Each app's `known-refused.txt` lists the files rhp refuses
today (keys are `<scanned dir name>/<path>`, e.g. `vendor/symfony/...`).

- CI fails only on a refused file that is **not** on the list.
- Listed files that now compile are reported (a `::notice` in CI) and never
  fail the job; delete those lines, or regenerate the list with
  `--write-known`, in the change that fixed them.
- `--php-lint` additionally runs `php -l` on each refused file and sets aside
  the ones php rejects too (broken or deliberately invalid vendor files).

## The request diff (`rhp-difftest app`)

```sh
cargo build --release -p rhp-cli -p rhp-difftest
python3 tests/apps/apps.py diff                       # --check-known, per app
target/release/rhp-difftest app laravel-13 --out /tmp/appdiff -v
target/release/rhp-difftest app symfony-7.4 --candidate "$(command -v php-cgi)"  # self-check
```

Each app's `requests.toml` is its request corpus: `[[request]]` entries with
an `id`, `method`, `path` (plus query), `headers` (`"Name: value"` strings),
`body`, `content_type`, an optional `flow` and the expected `status`.
Requests in one flow share a cookie jar; other requests start with an empty
one. `pass_status = { debug = 500 }` overrides `status` in one pass, and
`warmup = false` leaves a request out of the warm-up run (below). The `status` is checked against the reference only (any status below
500 when it is left out): if php-cgi doesn't answer as the corpus says, the
run stops with exit code 2, because a broken php-cgi setup would otherwise
make every request `DIFF`, or `SAME` when both engines print the same error
page. Header values and bodies
can use `{cookie:NAME}`, which is the jar's URL-decoded value, and
`{cookie-plain:NAME}`, which is the decrypted Laravel cookie value.
`{grab:NAME}` is what a request's `grab` pattern captured from its response
(`html = true` unescapes it; `{grab-json:NAME}` gives a JSON string, quotes
included), taken by each engine from its own response.

### How a run works

1. The harness snapshots the app's writable `state` (dirs, or single files
   such as Symfony's `config/reference.php`), and produces the
   pristine state (see warm-up below).
2. It runs the whole corpus through the reference
   `php-cgi -n -d opcache.enable=0`, then through the candidate
   `rhp --cgi -n -d opcache.enable=0`. The runs are sequential and use the
   same absolute app path. The state is restored from the pristine snapshot
   before each engine. Every request gets `env -i` plus `PATH`, `HOME`,
   `TZ=UTC`, `LANG=C` and the CGI variables (`SCRIPT_FILENAME`,
   `SCRIPT_NAME`, `REQUEST_URI`, `QUERY_STRING`, `REQUEST_METHOD`,
   `HTTP_HOST`, `SERVER_*`, `REMOTE_ADDR`, `CONTENT_TYPE`/`LENGTH`,
   `HTTP_COOKIE`, `HTTP_*` from `headers`, `REDIRECT_STATUS=1` and
   `DOCUMENT_ROOT`), plus the pass's `env`. The body goes on stdin. Each engine keeps its own cookie
   jar: php's cookies are never replayed to rhp.
3. Responses are parsed into a status, an ordered list of headers, the body
   and stderr. Named rules then normalize them, and the report lists the
   rules that fired:

   | rule | what it does |
   |------|--------------|
   | `date-header` | Rewrites every `Date` value (xmlrpc.php writes its own, `+0000`), and `Last-Modified` and `Expires` values that are HTTP dates, to `<HTTPDATE>` |
   | `cookie-expires` | Rewrites the `expires=` attribute of a `Set-Cookie` to `<DATE>` and a positive `Max-Age=` to `<SECS>` (both count from the second the response was made). `Max-Age=0`, a deletion, is kept |
   | `php-version` | Rewrites php's version in `X-Powered-By` to the candidate's |
   | `PHP_VERSION-differs` | Only when php is another patch release than rhp reports (CI's php right after a release): the result differs, but only in that each engine printed its own `PHP_VERSION` at the same places. It counts as `SAME`, and the summary says how many did |
   | `laravel-cookie` | Decrypts encrypted cookies with the `APP_KEY` from `.env` (AES-256-CBC, with the MAC checked) and shows them as `decrypted(<prefix>\|<value>)` |
   | `token-rename` | Renames each capture of the corpus `tokens` patterns, and each decrypted cookie value, to `<TOKn>`. Numbering follows the order of first appearance in the run, so equal tokens stay equal across headers, bodies, steps and written files |
   | `log-timestamp` | Masks ISO 8601 and `Y-m-d H:i:s` timestamps in stderr and in written files |
   | `database-time` | Only for `@database`, the dump of a database on a server (`--database`), whose times are not masked: a time that differs is hidden only when it lies as far from the start of its engine's run as the other one does, give or take the length of a run. So "now" and "now plus an hour" pass, while a wrong date, zone or expiry, and a change to seeded data, are differences |
   | `sqlite-dump` | Shows a written SQLite database (any file starting with `SQLite format 3`) as `sqlite3 <copy> .dump` prints it (with its write-ahead log; blobs that are text are shown as text), then applies the other file rules to that text. The bytes differ between any two runs (page layout, free list, change counter) |
   | `clock` | With `clock = true` in the corpus: masks the times an engine took from the clock during its run (`<TSNOW>`, `<DTNOW>`, `<MINUTENOW>`, ...) and a whole number of minutes, hours or days after (`<TSNOW+86400>`). Any other time stays, so another date in the data is a difference |
   | `body-length` | With `body_length = true` in the corpus: a `Content-Length` that is the size of the received body becomes `<BODY>` (pages with random ids vary in length). Any other value stays, so a wrong length is a difference |
   | `mask:<name>` | Applies a corpus `[[mask]]` (`name`, `pattern`, `replace`, `in = ["body", "headers", "stderr", "files", "paths", "database"]` where `paths` renames written files, and `pass = [...]` to limit it to some passes) |

4. The files each engine created, changed or deleted under the state dirs,
   such as compiled Blade views, the Twig cache and session files, are
   normalized the same way and compared as the pseudo-request `@files`.

When the run ends, the state dirs are put back as they were found, with the
times of files and directories (Drupal names a compiled template after its
directory's time).
`--check-known known-passing-requests.txt` fails only when a listed id is not
`SAME`. Ids that are newly `SAME` are printed as hints. `--write-known`
regenerates a list. Run it twice to check determinism.

### Warm-up: the Symfony prod cache

A cache warmed by `bin/console cache:warmup` is built by the CLI SAPI: the
container is compiled under `PHP_SAPI=cli`, and the cache adapter is chosen
by `PhpFilesAdapter::isSupported()`, which looks at the SAPI and the opcache
state. So the Symfony corpus sets `warmup = "corpus"`. The harness first
clears `var/cache` (what setup's CLI warm-up left), then runs the whole
corpus once through php-cgi. That snapshot is the pristine state for both
engines, and is the same thing a deploy does: warm once, serve many.

The snapshot then drops `var/cache/prod/twig` (`warmup_drop`), so each engine
compiles the Twig templates itself and the compiled output is diffed under
`@files`. With the container warm, rhp only has to *serve* the app; whether it
can also *compile* the container is the `cold` pass (below). Laravel uses
`warmup = "none"`: its views compile lazily, so each engine compiles them.

### Passes

The corpus runs once per pass. The `default` pass is the one described
above; each `[[pass]]` table adds another run of the corpus, under other
conditions, from the app state as the run found it:

```toml
[[pass]]
name = "debug"                 # [a-z0-9-]+
env = { APP_DEBUG = "1" }      # added to every request's environment, warm-up included
# warmup = "none"              # overrides the corpus `warmup`
# clear = ["var/cache"]        # state dirs emptied right before the pristine snapshot
# only = ["boom"]              # just these requests (and the rest of their flows)
# server = true                # one `php -S` / `rhp -S` process answers all requests
# ini = ["opcache.enable=1"]   # -d settings of this pass
```

Outside the default pass, report and known-list ids are `<pass>/<id>`
(`debug/w-error`, `cold/@files`), and `--out` writes to `<out>/<app>/<pass>/`.
`--pass <name>` (repeatable) runs only the named passes; `--check-known`
then skips the other passes' ids, and `--write-known` refuses it (the list
would lose them). PR CI runs the manifest's `pr_passes` (`default` without it); every pass runs nightly
(`apps-nightly.yml`). Comparing a written SQLite database needs the `sqlite3`
command (`sqlite3 .dump`); CI installs it when the runner lacks it.

- `debug` (Symfony: `APP_DEBUG=1`; Laravel: `APP_DEBUG=true`, which beats
  `.env` as both frameworks let the real environment win): the exception
  pages. Symfony's needs masks for the var-dumper ids (`sf-dump-<mt_rand>`),
  the log panel's times and object handles (`#58`); the masks name the pass.
- `server` (every app): one server process per
  engine answers the corpus, with opcache on, so state that leaks from one
  request into the next shows. It is also much faster than a process for
  each request.
- `cold` (Symfony): `warmup = "none"` and `clear = ["var/cache"]`, so each
  engine compiles the container, routes and Twig cache itself from an empty
  cache, and `@files` compares everything it wrote (with
  `container.build_id`/`build_time` masked). Resource metadata such as
  `ReflectionClassResource` hashes in `*.meta` files show up there.

## The console battery (`apps.py console`)

```sh
cargo build --release -p rhp-cli
python3 tests/apps/apps.py console                    # every app, --check-known
python3 tests/apps/apps.py console laravel-13 -- --only inspire,w-queue
python3 tests/apps/apps.py console wordpress-7.2 -- --candidate "$(command -v php)"  # self-check
python3 tests/apps/apps.py console symfony-7.4 --write-known
```

Each app's `console.toml` (the manifest's `console_list`) lists console
commands: `bin/console` for Symfony (33: `about`, `debug:*`, `lint:*`,
`cache:*`, `list` in every format, ...), `artisan` for Laravel (56 commands,
10 `tinker --execute` snippets and 10 workload scripts in
`laravel-13/console/`, each booting the console kernel and printing
support, view, security, validation, mail, HTTP, queue, database and
storage results) and wp-cli for WordPress (73: post, user, option, term,
comment, menu, widget, rewrite, cron, role, export, search-replace, media,
i18n, db, `eval` one-liners and the `eval-file` probes in
`wordpress-7.2/console/`). `console.py` runs them; its docstring has the
file format.

How a run works:

1. `target/apps-console/<app>/run/` gets a copy of the app. The `shared`
   paths (`vendor/`, WordPress core, `wp-cli.phar`) are copied once and
   never reset or compared, so they must stay read-only; the rest is copied
   fresh. A copy rather than symlinks: PHP resolves included paths, so a
   symlinked `vendor/` would autoload the app's classes from tests/apps.
2. `clear` paths are removed and the `prepare` commands run with `php -n`
   (Symfony: `cache:warmup` from an empty `var/`; WordPress: two boots that
   schedule its cron events). The result is the pristine state.
3. Each command runs from the pristine state, first as `php -n`, then as
   `rhp -n` (plus the list's `ini` settings), in `run/`, with `env -i`
   plus `PATH`, `HOME` and `TMPDIR` (emptied before each run), `TZ=UTC`,
   `LANG=LC_ALL=C`, `COLUMNS=120`, `NO_COLOR=1`, `TERM=dumb`, and stdin
   closed. After each run the files it changed are put back.
4. A command is `SAME` when the exit code, stdout, stderr and every file it
   created, changed or deleted are identical after the masks, with their
   permission bits. SQLite databases are compared by their SQL dump, other
   binary files by size and md5.

When php is another patch release than rhp reports, a command that differs
only in `PHP_VERSION` is `SAME` too, with `(but for PHP_VERSION: ...)` on its
line and a count in the summary (`version_gap.py`, which `tools.py` and
`composer_diff.py` use as well). Any other difference stays a `DIFF`, and
nothing is masked when the versions are equal.

Masks only hide what php itself varies from run to run (the self-check
against php reports every command `SAME`, three runs in a row), plus the
engines' paths:

| app | masks |
|-----|-------|
| all | the engine binary's path (`<PHP_BINARY>`) |
| Symfony | the container's build time and build id (`cache:clear`), the time `about` prints |
| Laravel | migration file times, `generated::` route names, durations and their dot padding, datetimes and Unix times of the run, session file names and CSRF tokens, `Inspiring` quotes (`inspire`, `make:component`, `make:view`), the key `key:generate --show` prints |
| WordPress | the extensions only php has in the update check's URL, datetimes and Unix times of the run, the export's channel date, Site Health's server time, password hashes, wpdb's random `%` placeholder |

A datetime or Unix time "of the run" (the `now-epoch` and `now-datetime`
builtins) is one taken between the command's start and end (2 seconds of
slack either side), masked `<NOW>`/`<NOWDT>`, or a whole number of minutes
after that, up to 400 days (an expiry, a schedule), masked with its offset,
`<NOW+3600s>`: an engine that computes another expiry does not match.
Earlier times stay as they are (a run spanning a minute boundary would
otherwise take fixed dates on the minute for times of the run).

Commands marked `network = true` need the internet (wp-cli's `core
verify-checksums` fetches the checksums with its own HTTP client, which
`WP_HTTP_BLOCK_EXTERNAL` does not stop): they run only with `--network`,
which the nightly passes; skipped, they stay on the known list. The site's
own HTTP requests are blocked, so `core check-update` and `language core
list` run offline and compare the same answer every time.

Each app's `known-passing-console.txt` lists the commands that are `SAME`
under rhp; CI's `apps-lint` job fails only when a listed one is not.
Commands that newly match are printed as hints; regenerate the list with
`--write-known` (run it twice). Outputs and diffs of the last run are in
`target/apps-console/<app>/out/`.

## Memory of long processes (`memory.py`)

```sh
python3 tests/apps/memory.py               # memory/grow.php, 29 kinds of work
python3 tests/apps/memory.py --worker      # a queue worker of laravel-ecosystem-13, 1000 jobs
python3 tests/apps/memory.py --server      # `-S` without opcache, 240 requests that compile 1.5 MB
```

Compares how much a process grows under rhp with how much it grows under
php; the limit (twice php's growth, and at least 1200 KB more than it, 16000 KB for the server) and
the retries are in the docstring. The rows whose garbage waits for the cycle
collector run 20 times as many rounds, with a limit of their own. `stream_context_create` is not in the list
yet: rhp keeps about 2 KB for each context (a note in `grow.php` says so).
The nightly's `memory` job runs all three.

## Apps on MySQL (`mysql_apps.py`)

```sh
docker run -d --name rhp-mysql -e MYSQL_ROOT_PASSWORD=root -p 33306:3306 mysql:8.4
export RHP_MYSQL_PORT=33306 RHP_MYSQL_CLIENT="docker exec -i rhp-mysql"
python3 tests/apps/mysql_apps.py setup
python3 tests/apps/mysql_apps.py console [APP] [--write-known] [-- OPTIONS]
python3 tests/apps/mysql_apps.py requests [APP] [--write-known] [-- OPTIONS]
```

`mysql/apps.toml` lists three of the apps above with a MySQL database:
WordPress without the SQLite drop-in (mysqli), Laravel with sessions, cache
and queue in the database (pdo_mysql, native and emulated prepares), and
Symfony with Doctrine and Messenger (pdo_mysql, and mysqli through DBAL).
`mysql/<app>/` holds only the files that differ. `setup` puts base and
difference together in `target/apps-mysql/<app>/`; edit the sources, not
those copies. `mysql/<app>/console.toml` is appended to the base's list, so
the base's commands run on MySQL too; `requests.toml` likewise.

It is the console battery with a server: every command starts from the same
dump, and two more things are compared like written files. `@db` is what
changed in `mysqldump`'s text of the database. `@wire` is what the command
sent: the apps connect to a fixed port where the harness listens, records
each login, query, prepare, execute and close in order, and passes it on. So
a statement closed at another moment, or a flag missing in the login, is a
difference even when the page is the same. Scrambles and times are masked.

Not listed as passing: WordPress's `e-fmt` and `dbquery`, which print object
ids that depend on when the cycle collector ran. The commands that start
`mysql` or `mysqldump` do not run on MySQL.

`requests` sends the request corpora through php-cgi and `rhp --cgi`. Both
start from the same database, and what the requests left there is compared
under `@files` as `@database` (`rhp-difftest app --database`). Laravel and
Symfony have routes of their own for it (`routes/shop.php`,
`src/Controller/ShopController.php`): Eloquent and Doctrine entities,
validation against a table, pagination, transactions that fail, sessions,
cache and queue in tables. WordPress runs its base corpus, without the page
of the SQLite plugin (`without` in `mysql/apps.toml`). PR CI runs the default
pass, `apps-nightly.yml` all of them.

## Adding a framework version

1. Create the app in `tests/apps/<framework>-<version>/`, e.g.
   `composer create-project symfony/skeleton:"8.1.*" symfony-8.1`, then add
   the same fixture routes as the existing app of that framework (copy its
   controller/routes/templates and committed `.env`).
2. Pin the framework: constrain every `symfony/*` component (or the
   framework's equivalents) to the version in `composer.json`, then
   `composer update --no-scripts`.
3. Add an `[[app]]` entry to `apps.toml` (copy the existing one for the same
   framework and change `name`/`version`).
4. `python3 tests/apps/apps.py setup <name>` and `smoke <name>` must pass under
   php; then `cargo build --release -p rhp-difftest` and
   `python3 tests/apps/apps.py lint <name> --write-known` to create its
   `known-refused.txt`.
5. Copy `requests.toml`, `console.toml` (and `console/`) and empty
   `known-passing-requests.txt` and `known-passing-console.txt` from the
   existing app of that framework. `python3 tests/apps/apps.py diff <name> --
   --candidate "$(command -v php-cgi)"` must report every request `SAME`,
   and `python3 tests/apps/apps.py console <name> -- --candidate "$(command
   -v php)"` every command.
6. Commit the app files, the lockfile, the lists and the manifest entry. The CI
   matrix picks the new entry up automatically.

## Dev tools (`tools.py`)

PHPUnit, PHPStan, Psalm, PHP-CS-Fixer and Rector, run on a small fixture
project under php and under rhp.

```sh
cargo build --release -p rhp-cli
python3 tests/apps/tools.py setup                  # composer install in tools/project
python3 tests/apps/tools.py diff                   # every tool; or name some: diff phpstan psalm
python3 tests/apps/tools.py diff rector --only 5,6 # selected command numbers
python3 tests/apps/tools.py diff --big psalm       # the big tier (minutes per command)
python3 tests/apps/tools.py diff phpunit --candidate "$(command -v php)"   # self-check
```

- `tools/project/` is the fixture: four classes in `src/` with deliberate
  issues (old array syntax, `strpos() !== false`, missing types, an unused
  variable, a call to a missing method, a wrong `@return`, a possibly-null
  call, badly formatted code), PHPUnit tests in `tests/` (12 tests: data
  provider, expected exception, one skipped and one failing), and each tool's
  configuration (`phpunit.xml`, `phpstan.neon`, `psalm.xml`,
  `.php-cs-fixer.dist.php`, `rector.php`, plus `phpstan-parallel.neon`,
  `.php-cs-fixer.parallel.php` and `rector-parallel.php` for runs with 2
  parallel workers). All caches are configured into `var/`.
  PHP-CS-Fixer 3.95 stops on php 8.6 ("supports PHP syntax only up to PHP
  8.5"), so its configurations call `setUnsupportedPhpVersionAllowed(true)`.
- `tools/project/big/MockTest.php` (with `phpunit-big.xml`) is a synthetic
  PHPUnit suite of 331 tests: mocks and stubs (generated code, `eval`),
  `#[RunInSeparateProcess]`, `#[Depends]`, a 300-case data provider,
  `#[TestWith]`, failure diffs of arrays, objects, strings, JSON, XML and
  files, warnings, notices, deprecations, risky and incomplete tests, `Error`
  and `TypeError`.
- The `big-*` configurations are the big tier: PHPStan (level 6 in parallel
  and in one process, level max) and Psalm (error level 1, 1 and 4 threads)
  on `vendor/symfony/console` and `vendor/nikic/php-parser/lib`, Rector (the
  PHP 8.4 set and five prepared sets) and PHP-CS-Fixer (`@Symfony`,
  `@Symfony:risky`, `@PER-CS`, `@PHP8x4Migration` on four directories of
  symfony/console), each sequential and with 4 workers, plus the synthetic
  suite with `--process-isolation`. They analyse code that `vendor/` already
  holds. Each command takes seconds under php and minutes under rhp, so they
  run only with `--big`, and CI runs them nightly (`tools-nightly.yml`).
- The tools are installed together: `composer.json` and `composer.lock` are
  committed, and the lock pins each version. `vendor/` and `tools/work/` are
  never committed.
- `tools.toml` lists the commands per tool: `--version`, `list`/`help`, the
  main analyse/test/fix commands with common flags, each output format and a
  parallel run where the tool has one; `big` lists the big tier. A command
  with `known = "reason"` differs for a known cause: it prints `KNOWN`
  and does not fail the run, or `FIXED` once it matches (drop the mark
  then). Today: Psalm's big-tier runs with 4 threads, whose output varies
  between php runs too.
- Each command runs on a fresh copy of the fixture in `tools/work/<tool>/`
  (`<tool>-big/` for the big tier; a clone of `vendor/` stays there), first
  under php, then under rhp, with a fixed environment: `HOME` inside the
  run directory, a short `TMPDIR` (`/tmp/rhp-tools-<uid>/<hash>-<run>`: Psalm's and
  Rector's workers put unix sockets there, and macOS allows 104 bytes per
  socket path), `TZ=UTC`, `LANG=LC_ALL=C`, `COLUMNS=120`,
  `NO_COLOR=1`, `TERM=dumb`, no CI variables, stdin closed, and
  `PHPRC=tools/php.ini` for both engines. A command is `SAME` when the exit
  code, stdout and stderr are byte-identical after normalisation and the
  files it left in the project (outside `vendor/` and `var/`) are identical
  too. Outputs and diffs are kept in `tools/work/<tool>-out/`.
- php runs as the executable `/proc/self/exe` names (its directory first
  on PATH), not through CI's `php` shim, which runs php under the shim's
  name and adds `-d extension=...` flags whenever a tool restarts itself
  with `-n`.
- The big tier's parallel configurations give each worker chunk 900 s and
  each command 3600 s: rhp is several times slower than php, more so on a
  loaded machine.
- `tools/php.ini` is a distribution-like php.ini (php-src's
  `php.ini-development` values), so neither engine falls back to its own
  build's file or to none. It sets `max_execution_time = 30`, which the CLI
  must override with 0, and `log_errors = On`, so every warning is also
  logged to stderr.
- Each line shows the CPU time (user + sys of the whole process tree,
  workers included) and the peak RSS under php and under rhp, and each
  tool's summary the CPU totals and their ratio, so speed is tracked too.

Normalisation only masks what php itself varies from run to run (the
self-check against php must report every command `SAME`), plus the engine's
path and one ceiling:

| rule | what it masks |
|------|---------------|
| `binary` | The engine binary's absolute path (`PHP_BINARY`), which differs by construction; never the bare name `php` |
| `phpstan-worker` | `(the forked worker)` / `(the spawned worker)` in PHPStan's peak-memory line: PHPStan forks only with its native `phpstan_turbo` extension, which rhp cannot load |
| `phpunit-time` | PHPUnit's `Time: 00:00.047, Memory: 18.00 MB` line |
| `phpunit-event-time`, `phpunit-event-memory` | The timestamps and memory figures in `--log-events-text` |
| `report-time`, `xml-time`, `xml-memory`, `json-time`, `json-memory` | Durations and memory figures in JUnit, TeamCity, XML and JSON reports |
| `teamcity-flow` | TeamCity's `flowId`, the process id |
| `progress-steps` | The intermediate steps of a Symfony progress bar (it redraws at most every 0.1 s); the first and last step are kept |
| `elapsed`, `memory` | Any other `<number> s/ms/seconds` and `<number> MB/MiB/...`, as in "in 0.088 seconds, 18.00 MB memory used" |

Commands marked `unordered` in `tools.toml` are parallel runs: PHP-CS-Fixer
and Rector print one block per file in the order the workers finish, which
php does not keep from one run to the next. Their output is put in a fixed
order before normalisation: JSON lists of per-file objects are sorted by
file name (and re-printed), and text blocks (`   1) src/Item.php`, up to the
next block or the closing `[OK]`/`Found ... of ... files` line) are sorted
and their numbers replaced with `#`. Everything else in the output is
compared as is. (PHPStan and Psalm sort their own output.)

## Composer (`composer_diff.py`)

```sh
cargo build --release -p rhp-cli
python3 tests/apps/composer_diff.py                          # every suite
python3 tests/apps/composer_diff.py --suite basic,stream     # some suites
python3 tests/apps/composer_diff.py --suite basic install show   # some commands
```

Each suite runs its commands through `php composer`, then `rhp composer`, in
the same directory with the same (emptied) `COMPOSER_HOME` and cache, and
compares exit code and output; then the files it lists as the two runs left
them (`composer.lock`, `vendor/`, ...). Needs network access.

| suite | what it runs |
|-------|--------------|
| `basic` | A project requiring monolog/monolog and psr/container: 29 commands from `about` to `install`, `require`, `update`, `audit`, `archive` and `init` |
| `stream` | The same project with `curl_multi_*` disabled, so Composer downloads over https through the stream layer and openssl: `install --no-cache`, `create-project` |
| `ziparchive` | The same with no `unzip`/`7z` on PATH, so Composer extracts with ZipArchive (as on a minimal CI image) |
| `symfony-7.4` | The fixture app's `composer.json` and lock: `install` runs Symfony Flex (a plugin) and the auto-scripts (`cache:clear`) under the engine; `dump-autoload -o`, `run-script auto-scripts` |
| `laravel-13` | The same for Laravel: `install`, `dump-autoload -o`, `run-script post-autoload-dump` (`artisan package:discover`), comparing `bootstrap/cache/{packages,services}.php` too |

- Both engines run as the same path, `WORK/bin/php`, a hard link to (or
  copy of) the engine: a symlink would not do, as both resolve `PHP_BINARY`
  through `realpath()`. So `PHP_BINARY` is the same, and so is the text
  Symfony Console wraps into its error blocks.
- Masks: timings, memory figures and dates; the OpenSSL and zlib versions
  (`diagnose`'s `OpenSSL version:` line, `lib-openssl` and `lib-zlib` in
  `show --platform`): each engine reports the headers it was built with,
  a fact of the build, not of the engine; the path of `WORK/bin/php` (a
  distribution php may still report its installed path); the secrets a recipe writes
  (`APP_SECRET`, `APP_KEY`) and Flex's session id.
- `show --platform` is compared on the extensions both engines load (an
  `ext-*` entry, and the `lib-*` entries its extension reports), with the
  column padding collapsed: Homebrew's php has 60-odd extensions, rhp fewer.
- `KNOWN` in the script lists differences with a known cause in rhp; they
  print `KNOWN` and do not fail the run. One that matches prints `FIXED`:
  remove it then.

## Findings recorded when the fixtures were created

- **Property hooks:** Symfony 7.4.22's and Laravel 13.39's vendor trees
  contain no property hooks or asymmetric visibility (grepped for property
  declarations followed by `{`; the only `private(set)` text is code that
  Symfony's `var-exporter` *generates* for user classes that have them).
  Symfony 8.1 uses hooks on `Request`/`Response` (every request), which is why
  the first fixtures pinned 7.4; `symfony-8.1` measures 8.1.11 next to it
  (all of its files compile).
- **Laravel and Symfony 7.4:** `laravel/framework` 13 requires
  `^7.4.0 || ^8.0.0` for every Symfony component it uses, so the 7.4 pins
  resolve without conflicts.
- **No database on the request path:** a `GET /` under php-cgi includes ~500
  files; `DatabaseServiceProvider` boots and constructs `DatabaseManager` and
  `ConnectionFactory`, but no connection, connector or PDO class is loaded,
  and no `database/database.sqlite` exists.
