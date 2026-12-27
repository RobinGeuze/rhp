# rhp

rhp is an engine for PHP 8.6 code, written in Rust. It parses PHP, compiles it
to a register-based bytecode and runs that on a VM, with the aim of printing
byte for byte what php 8.6 prints (the reference is php 8.6.1). Much of its
runtime is translated from php-src's C, and some php-src C is compiled in as is.
It is a very experimental hobby project: incomplete, and not for production use.

## Crates

The crates are in `crates/`, the test tooling in `tools/`.

- **rhp-values**: PHP's value model (the zval): copy-on-write byte strings and ordered arrays, objects,
  references. Type juggling, float formatting, memory accounting and the operators (`ops`) every crate shares.
- **rhp-bytecode**: the register-based instruction set, as plain data: the compiler emits it and the VM
  runs it, without either depending on the other. Also holds php's stub signatures of the builtins.
- **rhp-compiler**: parses PHP 8.6 with [mago-syntax](https://github.com/carthage-software/mago) and compiles
  the AST to bytecode. Refuses what rhp does not support with the file and line (`RHP_UNSUPPORTED: ...`).
- **rhp-builtins**: the runtime library: php's functions, constants and classes and about 30 extensions, laid
  out like php-src. Links PCRE2, OpenSSL, libcurl, libxml2, ICU, zlib, bzip2, libzip, GMP, libsodium, oniguruma, libintl and iconv, and opens libgd on first use.
  mysqli and pdo_mysql run on a Rust port of php's own MySQL client, mysqlnd ([docs/design/mysql.md](docs/design/mysql.md)).
- **rhp-csrc**: compiles C that rhp uses unmodified (php-src's crypt() code, timelib, the calendar conversions, libmagic with its
  magic database, the built-in web server's HTTP parser, lexbor, uriparser, the Argon2 reference code) into static archives, with safe Rust wrappers and every C
  symbol renamed `rhp_*`.
- **rhp-mbfl-sys**: php-src's libmbfl (LGPL-2.1) and php_unicode.c (BSD-3-Clause), vendored and linked
  statically in a crate of their own. mbstring runs on them, through rhp-builtins' default-on `mbstring-libmbfl` feature.
- **rhp-vm**: runs the bytecode: calls, classes and objects, generators, exceptions, include and eval,
  streams. Also an opcache-style compiled-script cache (no optimizer or JIT) and a request's engine state.
- **rhp-sapi**: the request layer: `run_request` runs one PHP request through a `Sapi` trait that
  the embedding server implements (streamed bodies, per-thread timeouts, `fastcgi_finish_request`,
  FrankenPHP-style worker mode). Contains the CLI SAPI, the built-in web server (`rhp -S`) and a php-cgi compatible CGI SAPI.
- **rhp-cli**: the `rhp` binary: php's command line (a script, `-r`, `-d`, `-n`, `-f`, ...) on top
  of rhp-sapi. With `--cgi`, or when the binary is named `php-cgi`, it behaves as php-cgi.
- **rhp-difftest** (`tools/`): differential tests against a real php and php-cgi: php-src's .phpt suite,
  goldens, the fixture apps and extension sweeps. Also generates the tables taken from php-src, and this README's.

## PHP test support

php-src's own tests (every `.phpt` file at the php-8.6.1 tag, less the opcode
dumps in `tests/phpt/ignored.txt`) that rhp passes, meaning its output equals
php's. CI checks every listed test against php 8.6 on each change
(`tests/phpt/known-passing.txt`, and `known-passing-mysql.txt` and
`known-passing-pgsql.txt` for the tests that need a MySQL or PostgreSQL server;
see [tests/phpt/README.md](tests/phpt/README.md)).
A test that php skips, or that the harness does not run, counts as not
passing, so the percentages are of all php-src tests.

On 2026-12-25 every test of `known-passing.txt` matched php 8.6.1 on macOS,
except the 46 whose own `--SKIPIF--` skips them there.

<!-- phpt-table start: written by `rhp-difftest gen readme`; edit only the notes -->
| area | passing | total | % | notes |
|---|---:|---:|---:|---|
| Zend/tests | 5,582 | 5,739 | 97.3% | fibers 122/122, lazy objects 229/230 |
| tests | 868 | 910 | 95.4% | php-src's tests of the language, functions, classes and output |
| sapi/cli | 118 | 131 | 90.1% | tests that spawn the php binary run rhp, the `-S` server tests included |
| sapi/cgi | 25 | 26 | 96.2% | `rhp --cgi` against php-cgi |
| ext/standard | 3,625 | 4,111 | 88.2% | |
| ext/bcmath | 170 | 171 | 99.4% | the `bc*` functions and `BcMath\Number` |
| ext/bz2 | 32 | 36 | 88.9% | libbz2 1.0.8, linked statically |
| ext/calendar | 49 | 55 | 89.1% | php-src's calendar conversions, compiled in (rhp-csrc); the 6 others skip (32-bit) |
| ext/ctype | 48 | 49 | 98.0% | |
| ext/curl | 184 | 206 | 89.3% | on libcurl |
| ext/date | 727 | 748 | 97.2% | on timelib, compiled in (rhp-csrc) |
| ext/dom | 909 | 928 | 98.0% | the `DOMDocument` API and the `Dom\` API on libxml2, HTML5 parsing and CSS selectors on lexbor (rhp-csrc) |
| ext/exif | 107 | 107 | 100.0% | a port of exif.c, reading through the stream layer |
| ext/fileinfo | 63 | 68 | 92.6% | php's bundled libmagic and magic database, compiled in (rhp-csrc); the 5 others skip |
| ext/filter | 127 | 130 | 97.7% | all functions and filters; `uri_parser_class` takes the parsers of ext/uri |
| ext/ftp | 66 | 66 | 100.0% | FTP and FTPS, active and passive |
| ext/gd | 287 | 345 | 83.2% | on libgd; php skips the others (bundled libgd, GD formats, 32-bit) |
| ext/gettext | 20 | 20 | 100.0% | on libintl (glibc's on Linux) |
| ext/gmp | 103 | 106 | 97.2% | on libgmp |
| ext/hash | 86 | 87 | 98.9% | all 60 algorithms, `mhash` and `hash_hkdf` |
| ext/iconv | 82 | 84 | 97.6% | the system iconv |
| ext/intl | 523 | 571 | 91.6% | on ICU: every class and function, reported as loaded |
| ext/json | 111 | 111 | 100.0% | |
| ext/libxml | 24 | 32 | 75.0% | on libxml2 |
| ext/mbstring | 457 | 458 | 99.8% | on php-src's libmbfl (rhp-mbfl-sys); mb_ereg* on oniguruma |
| ext/mysqli | 476 | 500 | 95.2% | on a Rust port of mysqlnd, checked against MySQL 8.4; php skips the others (PAM, MySQL 9, debug builds, ...), except one that prints a thread id |
| ext/opcache | 961 | 1,037 | 92.7% | the compiled-script cache only; no optimizer, JIT or file cache |
| ext/openssl | 274 | 291 | 94.2% | on OpenSSL |
| ext/pcntl | 56 | 70 | 80.0% | |
| ext/pcre | 174 | 178 | 97.8% | PCRE2, linked statically |
| ext/pdo | 135 | 135 | 100.0% | PDO core; the driver tests run against pdo_sqlite and pdo_mysql through their `--REDIRECTTEST--` |
| ext/pdo_mysql | 163 | 171 | 95.3% | `Pdo\Mysql` on the same mysqlnd; php skips the others |
| ext/pdo_pgsql | 90 | 94 | 95.7% | `Pdo\Pgsql` on libpq, checked against PostgreSQL 18 |
| ext/pdo_sqlite | 94 | 101 | 93.1% | `Pdo\Sqlite` on libsqlite3, linked statically |
| ext/pgsql | 103 | 109 | 94.5% | on libpq, opened on first use |
| ext/phar | 593 | 612 | 96.9% | reads, writes and runs native, tar and zip archives |
| ext/posix | 63 | 63 | 100.0% | |
| ext/random | 70 | 71 | 98.6% | the functions, `Random\Randomizer` and the engines |
| ext/readline | 19 | 35 | 54.3% | on libedit: the functions, history, the callback interface and the interactive shell (`php -a`) |
| ext/reflection | 575 | 582 | 98.8% | |
| ext/session | 287 | 293 | 98.0% | |
| ext/shmop | 3 | 7 | 42.9% | |
| ext/simplexml | 166 | 169 | 98.2% | on libxml2 |
| ext/soap | 676 | 683 | 99.0% | client, server and WSDL cache, on libxml2 |
| ext/sockets | 109 | 140 | 77.9% | the socket calls, `socket_sendmsg`/`socket_recvmsg` and the multicast options included, `AddressInfo` and the constants |
| ext/sodium | 44 | 44 | 100.0% | on libsodium, linked statically |
| ext/spl | 812 | 823 | 98.7% | |
| ext/sqlite3 | 103 | 108 | 95.4% | `SQLite3` on the libsqlite3 pdo_sqlite links |
| ext/sysvmsg | 9 | 10 | 90.0% | |
| ext/sysvsem | 2 | 3 | 66.7% | |
| ext/sysvshm | 14 | 17 | 82.4% | |
| ext/tidy | 52 | 53 | 98.1% | on libtidy, linked statically |
| ext/tokenizer | 51 | 54 | 94.4% | a port of the Zend scanner |
| ext/uri | 605 | 611 | 99.0% | `Uri\Rfc3986` on uriparser, `Uri\WhatWg` on lexbor |
| ext/xml | 63 | 73 | 86.3% | on libxml2 |
| ext/xmlreader | 63 | 65 | 96.9% | on libxml2 |
| ext/xmlwriter | 53 | 53 | 100.0% | on libxml2 |
| ext/xsl | 87 | 89 | 97.8% | on libxslt and libexslt |
| ext/zip | 151 | 154 | 98.1% | `ZipArchive` on libzip |
| ext/zlib | 160 | 172 | 93.0% | system zlib |
| other ext/ | 0 | 785 | 0.0% | |
| other sapi/ | 0 | 256 | 0.0% | |
| **total** | **21,749** | **24,006** | **90.6%** | |

Not implemented, so counted under other ext/: com_dotnet, dba, dl_test, enchant, ffi, imap, ldap, odbc, pdo_dblib, pdo_firebird, pdo_odbc, skeleton, snmp, zend_test; other sapi/: apache2handler, fpm, phpdbg.
<!-- phpt-table end -->

## Application support

Measured on 2026-12-23 to 26 against php 8.6.1 (the nightly big tiers and the
`create-project` run: 2026-11, against php 8.5); only what was checked is listed.

| application | version | what works |
|---|---|---|
| Composer | 2.11.4 (phar) | `composer_diff.py`: 29 commands on a small project (`install`, `update`, `require`, `remove`, `reinstall`, `audit`, `archive`, `init`, ...), downloads over the stream layer instead of curl, extraction with ZipArchive instead of `unzip`, and installs of the Symfony 7.4 fixture (Flex plugin, auto-scripts and `cache:clear` run by rhp): every command prints what php prints on macOS (on Linux, the three `install` runs that install monolog count 2 more package suggestions than php; cause not found yet) and leaves the same `composer.lock` and `vendor/` (`show --platform` compared on the extensions both engines load, `lib-*` lines included, the OpenSSL header version masked). On the Laravel fixture, `install`, `dump-autoload -o` (php's `installed.php` and `autoload_static.php`), `package:discover`, `require`, `update`, `outdated` and the app's `artisan --version` print and write what php does, with `ext-fileinfo` required (no platform requirement ignored). `create-project laravel/laravel` (with `ext-fileinfo` ignored) runs the app's migration and writes the same SQLite database; at the last check it counted 67 suggestions where php counts 51 (before ext/sockets, sodium, calendar and gettext existed; not re-measured). |
| Symfony (skeleton + twig-bundle + mime, `tests/apps/symfony-7.4`) | 7.4.22 | All 1,835 of its PHP files compile under rhp. Its 32-request corpus (sessions, flashes, redirects, URL generation, cookies, error pages, streamed and file responses with Range and HEAD, ETags, uploads, Twig, PUT/PATCH) answers like php-cgi in all three passes (`default`, `debug` with `APP_DEBUG=1`, `cold` from an empty cache), and the files it writes (Twig cache, logs, compiled container, the routing `*.meta` files of a cold cache) are identical. All 33 `bin/console` commands of its console battery (`about`, `list`, `debug:router`, `debug:container`, `debug:twig`, `lint:*`, `cache:clear`, `cache:warmup`, `cache:pool:clear`, ...) print and write what php does. The corpus also gets php's answers on the built-in server with opcache. |
| Symfony (skeleton + twig-bundle + mime, `tests/apps/symfony-8.1`) | 8.1.11 | All 1,901 of its PHP files compile under rhp. Its 32-request corpus (sessions, flashes, redirects, URL generation, cookies, error pages, streamed and file responses with Range and HEAD, ETags, uploads, Twig, PUT/PATCH) answers like php-cgi in all three passes (`default`, `debug` with `APP_DEBUG=1`, `cold` from an empty cache), and the files it writes (cold-cache routing `*.meta` included) are identical. All 33 `bin/console` commands of its console battery print and write what php does. With Doctrine and Messenger on MySQL 8.4 (`mysql_apps.py`: pdo_mysql, and mysqli through DBAL), all 57 commands do, and leave the same database and send the same queries. The corpus also gets php's answers on the built-in server with opcache and, with 138 request ids, on MySQL 8.4. |
| Laravel (laravel/laravel, `tests/apps/laravel-13`) | 13.39.0 | All 8,167 of its PHP files compile under rhp. Its 23-request corpus (CSRF flows, Blade components and slots, `Js::from`/`@js`, a sync job and a queued closure, `CarbonPeriod`, `Rule::enum` with old input, multipart uploads, a throwing route, `Number::*`) answers like php-cgi in both passes (`default`, `debug` with `APP_DEBUG=true`, so the exception page too), with the same compiled views and session files. Its own `vendor/bin/phpunit` passes (2 tests) as under php. Its console battery: all 76 commands print and write what php does: the 56 `artisan` commands (`vendor:publish --tag=laravel-errors` included), the 10 `tinker --execute` snippets and the 10 workload scripts (Blade, security, validation, mail, HTTP, queue and events, database, `Storage`, `Number::*`, ...). Eloquent and migrations on SQLite match php. On MySQL 8.4 through pdo_mysql (`mysql_apps.py`: sessions, cache and queue in the database, native and emulated prepares), all 93 commands leave the same database and send the same queries too. The corpus also gets php's answers on the built-in server with opcache and, with 80 request ids, on MySQL 8.4. |
| WordPress (+ SQLite Database Integration 3.2.1, `tests/apps/wordpress-7.2`) | 7.2 | All 1,725 of its PHP files (core, the SQLite plugin, the fixture's config and mu-plugin) compile under rhp. Its 61-request corpus (archives, feeds, embeds, REST, sitemaps, login, xmlrpc, a comment, admin-ajax and 19 wp-admin screens logged in through a test-only mu-plugin) answers like php-cgi, and the SQLite database it writes dumps the same. All 73 wp-cli 3.0.1 commands of its console battery (post, user, option, term, comment, menu, widget, rewrite, cron, role, export, search-replace, db, `help`, `eval` and `eval-file` probes) print what php prints and leave the same database (`media import` of a PNG and a JPEG, `i18n make-pot` and `core verify-checksums` included; the update check lists the loaded extensions in its URL, compared on those both engines have). With stdout redirected to a file, `help` keeps a boot-time deprecation that php's pager overwrites (rhp does not seek a dup'd `STDOUT`). On MySQL 8.4 through mysqli (`mysql_apps.py`, which also compares the database and the queries sent), 79 of 81 commands match; the other two print an object's number, which is lower than php's. The corpus also gets php's answers on the built-in server with opcache and on MySQL 8.4. |
| WooCommerce (+ Advanced Custom Fields, Yoast SEO, Storefront and Twenty Twenty-Five, `tests/apps/woocommerce-11.4`) | 11.4.1 | All 5,922 scanned PHP files compile under rhp. Its request corpus (shop, product, cart and checkout pages, an order placed through the Store API, order admin, reports, a classic and a block theme) answers like php, with a process per request and on the built-in server with opcache, and leaves the same database. All 23 commands of its console battery print and write what php does. |
| Laravel with Livewire, Filament, Sanctum, Fortify, Telescope, Horizon, spatie/laravel-permission, Laravel Excel and dompdf (`tests/apps/laravel-ecosystem-13`) | 13 | All 15,758 scanned PHP files compile under rhp. Its 60-request corpus (Livewire updates, Filament's login, tables and forms, API tokens, permissions, PDF and Excel files, Telescope, Horizon's page) answers like php, with a process per request and on the built-in server with opcache. All 36 commands of its console battery match, and a queue worker's growth over 1,000 jobs in one process stays within the limit set from php's growth. |
| Drupal (+ drush 13.8.1, `tests/apps/drupal-11`) | 11.5.1 | Its PHP files compile under rhp, but for one deliberately invalid test file that php refuses too. Its 60-request corpus (pages, two languages, views, search, media, forms, admin) answers like php, with a process per request and on the built-in server with opcache. All 40 drush commands of its console battery match, cron and `site:install` included: a site installed by rhp has the same database as one installed by php. |
| MediaWiki (24 bundled extensions, 4 skins, `tests/apps/mediawiki-1.47`) | 1.47.2 | All 11,663 of its PHP files compile under rhp. Its 86-request corpus (wikitext and Parsoid pages in every skin, diffs, special pages, the action and REST APIs, ResourceLoader's Less and minified JavaScript, login, editing, moving) answers like php, with a process per request and on the built-in server with opcache, and leaves the same database. All 43 commands of its console battery match, a wiki installed by each engine included. |
| PHPUnit (`tests/apps/tools`) | 13.4.6 | All 34 checked commands print what php prints: `--version`, `--help`, the `--list-*` commands, configuration validation and migration, test runs (passing, failing and skipped tests, data providers, `--filter`, `--group`, `--stop-on-failure`, random order with a seed), every output format (testdox, TeamCity, debug, JUnit, event log), and a synthetic suite of 331 tests (mocks and stubs, failure diffs, warnings, notices and deprecations, `#[RunInSeparateProcess]`, `#[Depends]`, a 300-case data provider). The nightly big tier runs that suite with `--process-isolation`, `--debug`, `--teamcity` and `--repeat 3`, also as php does. |
| PHP-CS-Fixer (`tests/apps/tools`) | 3.95.28 | All 25 checked commands print what php prints: `--version`, `list`, `help`, `describe`, `list-sets`, `list-files`, `check` and `fix` (dry runs with `--diff`, real fixes that write the same files, `--rules`, `--stop-on-violation`, a single path, without cache) in every output format, and with 2 parallel workers (the harness compares the per-file blocks of a parallel run in any order: php's own order changes from run to run). The nightly big tier fixes 57 files of symfony/console with `@Symfony`, `@Symfony:risky`, `@PER-CS` and `@PHP8x4Migration`, sequentially and with 4 workers, like php. |
| Psalm (`tests/apps/tools`) | 7.0.3 | All 24 checked commands print what php prints: `--version`, `--help`, analysis single-threaded and with `--threads=2` (amphp's event loop on fibers), every checked output format including `xml`, `--show-info`, `--stats`, `--find-dead-code`, `--set-baseline` and `--alter` (psalter, with and without `--dry-run`). The nightly big tier (error level 1) on `vendor/nikic/php-parser/lib` and `vendor/symfony/console`: single-threaded, the same issues as php; with 4 threads php's own output varies from run to run (issue order, an issue reported in some runs only), and rhp's varies the same way. |
| PHPStan (`tests/apps/tools`) | 2.3.7 | All 25 checked commands print what php prints, with the default 128M memory limit: `--version`, `list`, `help analyse`, `diagnose`, `dump-parameters`, the result-cache commands, and `analyse` at several levels, on one file, in parallel, with `--generate-baseline` and in every error format. rhp cannot load PHPStan's optional `phpstan_turbo` extension, so PHPStan spawns its worker where php forks it; the harness masks the word in `analyse -v`'s peak-memory line. The nightly big tier analyses `vendor/symfony/console` (682 errors at level 6, in parallel and in one process, and level max) like php. |
| Rector (`tests/apps/tools`) | 2.8.4 | All 20 checked commands print what php prints: `--version`, `list`, `help process`, `list-rules` (text and JSON) and `process` (dry runs with and without diffs, real runs that write the same files, a single file, `--only`, `--max-changes`, `--rules-summary`, `--clear-cache`, `--debug`, 2 parallel workers, and JSON, GitHub and GitLab output). The nightly big tier runs the PHP 8.4 set and five prepared sets over symfony/console (154 changed files), sequentially and with 4 workers, like php. |

## Build and test

```sh
cargo build --release
cargo test --workspace           # unit tests, and the golden suite against recorded php output
target/release/rhp script.php
```

With a php on PATH (or `RHP_PHP` naming one), `cargo test` also compares rhp
against it live. Those comparisons expect php 8.6.1 and can fail on another
version.

The build needs Rust 1.99 or later and the C libraries rhp links: on macOS
php's own Homebrew dependencies (pcre2, openssl, curl, icu4c, libzip, gd, gmp) and
the Command Line Tools; on Debian/Ubuntu the `-dev` packages that
[.github/actions/native-deps](.github/actions/native-deps) installs (see
[docs/design/libraries.md](docs/design/libraries.md)). Design notes are in
[docs/design/](docs/design/), starting with
[bytecode.md](docs/design/bytecode.md); the fixture apps are described in
[tests/apps/README.md](tests/apps/README.md).

## Licence

- rhp's own code is MIT OR Apache-2.0, at your option ([LICENSE-MIT](LICENSE-MIT), [LICENSE-APACHE](LICENSE-APACHE)).
- Translated php-src code is also PHP-3.01 or Zend-2.0 (taken before php 8.6) or BSD-3-Clause (since); other third-party code keeps its licence, notably libmbfl (LGPL-2.1, vendored in `crates/rhp-mbfl-sys`, linked statically) and libgmp (LGPL-3.0, linked dynamically) ([THIRD-PARTY-NOTICES](THIRD-PARTY-NOTICES)).
- This product includes PHP software, freely available from <http://www.php.net/software/>, and the Zend Engine, freely available at http://www.zend.com.
- rhp is not affiliated with or endorsed by The PHP Group or Zend; it prints php's version and credit strings only for compatibility.
- Source only: anyone shipping an rhp binary must include LICENSE-*, THIRD-PARTY-NOTICES, the Rust crates' notices and libmbfl's source.
