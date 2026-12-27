# Request state outside the `Vm`

A thread runs one live `Vm` at a time, from `Vm::new` until the `Vm` is
dropped (see [`sapi.md`](./sapi.md), *Threading model*). State that
builtins, the compiler or the VM keep outside the `Vm` struct lives in
`thread_local!`s, as php's ZTS build keeps its module globals per thread.
This is every one of them, what it holds and how a request gets a clean
copy. Every module (`ModuleDef`, `module.rs`) states its reset hook,
`no_state` when it has none, so a module cannot forget one: a new
`thread_local!` must go into this table and, when it holds request state,
into its module's `reset` (a SAPI's state into its `SapiDef`'s).
`rhp_builtins::reset_request_state` (`registry.rs`) runs every module's
reset in module order, then every SAPI module's, then
`rhp_values::reset_dropped_streams`; no reset may depend on another's. rhp-vm's `lifecycle::reset_request_state` runs it, with the VM's
own resets, first thing in `Vm::new` and again when the `Vm` drops (after
its values), so an idle thread holds nothing of its last request.

Kinds:

- **request**: belongs to one request; reset when its engine is dropped and
  again when the next one starts.
- **call**: lives only while one call runs (a guard pops it, or the caller
  takes it right after); empty between calls. Some are also cleared at
  request start, in case a call was cut short.
- **thread**: a cache or setup shared by every request on the thread; holds
  nothing a script can change or see.
- **startup**: filled before a request starts, also by the preload engine
  that runs first, and emptied by the request's start; neither a new
  engine nor the preload one going away may drop it.

## rhp-builtins

| where | static | kind | reset by |
|---|---|---|---|
| `zend/virtual_cwd.rs` | `CWD` (the request's working directory, and a descriptor of it), `UMASK` | request | `virtual_cwd::reset_state` |
| `zend/call_stack.rs` | `RESERVED` (`EG(reserved_stack_size)`; the limit itself is rhp-values' `BOUNDS`) | request | set by `call_stack::init` at request start |
| `zend/fibers.rs` | `BLOCKING` (fiber switches blocked while tick functions or signal handlers run) | call | `SwitchBlock` guards |
| `zend/virtual_cwd/realpath_cache.rs` | `CACHE` (php's realpath cache; php keeps it per thread under ZTS, across requests) | thread (entries, emptied when a request's realpath_cache_size/ttl/open_basedir differ); request (settings) | `realpath_cache::reset_state` (settings only), `clearstatcache(true)`, unlink/rename/rmdir |
| `main/ini.rs` | `INI`, `INI_STARTUP` (ini overrides, `-d` values), `ERROR_REPORTING` (the level where `@` or a fiber's start set it aside from the directive), `CONFIG` (php's `configuration_hash`), `OPENED_PATH`, `SCANNED_FILES` | request | `ini::reset_state` |
| `main/fopen_wrappers.rs` | `BASEDIR`, `ACTIVE` (open_basedir, its entries expanded after an ini_set) | request | `fopen_wrappers::reset_state` |
| `main/ini.rs` | `STARTUP_DIAGS` | request | `ini::reset_state` |
| `main/ini.rs` | `GENERATION` (bumped on every ini change; opcache's directive memo) | thread, only grows | — (bumped by `ini::reset_state`) |
| `main/mod.rs` | `CONNECTION_STATUS` (`PG(connection_status)`) | request | main's reset; a worker's request start |
| `diag.rs` | `UNKNOWN_WRAPPER_WARNED` (the running open already warned about its wrapper); `EH_THROW`, `EH_CLASS` (`EG(error_handling)`, `EG(exception_class)`) | call | the open that reads it; a guard |
| `zend/mod.rs` | `ASSERTIONS` (`EG(assertions)`) | request | `ini::reset_state` |
| `zend/exceptions.rs` | `IGNORE_ARGS`, `STRING_PARAM_MAX_LEN` (the `zend.exception_*` directives) | request | `exceptions::reset_ini` via `ini::reset_state` |
| `zend/language_parser.rs` | `PARSE_WARNINGS` (what the grammar actions of the running parse raised) | call | taken after the parse |
| `zend/weakrefs.rs` | `REGISTRY` (`EG(weakrefs)`, by object id) | request | `weakrefs::reset` |
| `registry.rs` | `TABLES` (the built-in constants by name, one table per SAPI kind; a request's own constants are in its `Vm`) | thread, as php's persistent constants | — |
| `registry.rs` | `DISABLED`, `ANY_DISABLED` (`disable_functions`) | request (set before anything compiles) | `registry::reset_disabled` via `ini::reset_state` |
| `ext/opcache/mod.rs` | `ACCEL_LOG` (opcache's startup messages) | startup | emptied by `start_request` |
| `main/streams/mod.rs` | `LAST_OS_ERR`, `WRAPPER_ERR` (the last failure's errno / wrapper message) | call | `streams::reset_state` |
| `main/streams/stream_errors.rs` | `STATE` (the errors running stream operations collected, and whether the running builtin is outside its operation, call; the errors of the operations that ended, for `stream_last_errors()`, request), `PENDING` (whether there are any to report) | request | `stream_errors::reset_state` |
| `main/streams/userspace.rs` | `CURRENT_FILENAME`, `IN_USER_INCLUDE` (the URL a user wrapper is opening, and whether an include opens it); `STAT_CACHE` (php's one-entry stat cache) | call; request | `userspace::reset_state` via `streams::reset_state` |
| `ext/standard/var.rs` | `VIEWS` (`__debugInfo` / handler views while formatting) | call | `var::clear_views` |
| `ext/standard/var.rs` | `DUMPING` (the arrays and objects `var_dump` / `debug_zval_dump` are inside of: php's recursion guards) | call | emptied as each dump returns |
| `ext/standard/var.rs` | `SER`, `UNSER`, `SERIALIZE_LOCK` (`BG(serialize)`, `BG(unserialize)`, `BG(serialize_lock)`: what nested calls share) | call | emptied as the outermost call returns; `var::reset_state` |
| `ext/standard/assert.rs` | `G` (`ASSERTG`: the assert settings and callback) | request | `assert::reset_state` via `ini::reset_state` |
| `ext/phar/mod.rs` | `GLOBALS` (a weak reference to the module's other globals, which the `phar://` wrapper of the `Vm` holds) | request | `phar::reset` |
| `ext/phar/intercept.rs` | `INTERCEPTED` (`PHAR_G(intercepted)`) | request | `phar::reset` |
| `ext/standard/uniqid.rs` | `PREV` (the last time `uniqid()` handed out) | thread | — |
| `main/poll/io_poll.rs` | `WATCHED` (the active watchers of each watched stream, by stream id) | request | `poll::io_poll::reset_state` |
| `main/poll/io_poll.rs` | `CASTING` (the stream a cast error is about) | call | `poll::io_poll::reset_state` |
| `ext/standard/array.rs` | `OBJECT_POS` (objects' internal array pointers, by object id) | request | `array::reset_state` |
| `main/streams/filter.rs` | `VOLATILE` (the filter patterns `stream_filter_register` added: php's volatile filter hash) | request | `filter::reset_state` via `user_filters::reset_state` |
| `ext/standard/user_filters.rs` | `USER_FILTERS` (registered filter names and their classes) | request | `user_filters::reset_state` |
| `main/streams/xp_socket.rs` | `BOUND_UNIX` (Unix socket paths bound relative to the request's directory, and the names given) | request | `xp_socket::reset_state` |
| `ext/json/mod.rs` | `LAST_ERROR` | request | `json::reset_state` |
| `ext/json/mod.rs` | `SERIALIZING` (objects whose `jsonSerialize()` runs: php's JSON guard) | call | emptied as each call returns |
| `ext/filter/mod.rs` | `INPUT` (the raw GET/POST/COOKIE/SERVER/ENV arrays filter_input reads, set by the engine as it builds the superglobals) | request | `filter::reset_state` |
| `ext/pcre/php_pcre.rs` | `LAST_ERROR` | request | `php_pcre::reset_state` |
| `ext/pcre/mod.rs` | `STATE` (contexts, JIT stack, `pcre.*` settings, pattern cache, character tables) | request (settings); thread (contexts; the cache, up to 4096 patterns, as php keeps it across requests: an entry keeps the JIT state it was compiled with, and its key names the locale `setlocale` gave LC_CTYPE, see `CTYPE_STRING`; that locale's character tables) | `pcre::reset` via `php_pcre::reset_state` (settings only) |
| `ext/standard/string.rs` | `STRTOK` | request | `string::reset_state` |
| `ext/random/mod.rs` | `MT` (mt_rand state) | request | `random::reset_state` |
| `sapi/cli.rs` | `TITLE` (`cli_set_process_title` in a host's process; the `rhp` command writes to its argument area, `sapi/ps_title.rs`) | request | `cli::reset_state` (php-cli's `SapiDef` reset, run whatever the SAPI) |
| `ext/standard/basic_functions.rs` | `ENV_OVERLAY` (`putenv` changes) | request | `basic_functions::reset_state` |
| `ext/standard/basic_functions.rs` | `TICK_FUNCS` (`register_tick_function`) | request | `basic_functions::reset_state` |
| `ext/standard/basic_functions.rs` | `TICK_NEXT_ID` (ids of the tick functions) | thread, only grows | — |
| `ext/standard/basic_functions.rs` | `ORIG_TZ` (the TZ `putenv` replaced in the process environment) | process, as in php | `basic_functions::reset_state` restores it |
| `ext/standard/basic_functions.rs` | `ORIG_LOCALE_VARS` (the `LC_*`/`LANG`/`LANGUAGE` values `putenv` replaced in the process environment, for gettext) | process, as in php | `basic_functions::reset_state` restores them |
| `ext/standard/string.rs` | `LOCALE_CHANGED` (the C library's locale, set by `setlocale`) | process, as in php | `string::reset_state` resets the locale |
| `ext/standard/string.rs` | `CTYPE_STRING` (`BG(ctype_string)`: the locale `setlocale` gave LC_CTYPE, none for "C") | request | `string::reset_state` |
| `ext/standard/url_scanner_ex.rs` | `STATE`, `SESSION_STATE` (the URL rewriters of `output_add_rewrite_var` and of trans-sid) | request | `url_scanner_ex::reset_state` |
| `ext/standard/browscap.rs` | `DATA` (the parsed browscap file) | thread (php: process) | — |
| `main/sapi.rs` | `SAPI_NAME`, `SAPI_DEF` (its `SapiDef` and bit), `SAPI_INI`, `ADDITIONAL` (whether `additional_functions` are registered) | request | `sapi::reset_state`, then `set_sapi` in `Vm::new` |
| `zend/timeout.rs` | `THREAD_TIMER` (the thread's interrupt and timed-out flags, shared with the watchdog), `THREAD_SECONDS` (`EG(timeout_seconds)`) | thread (flags); request (seconds) | `timeout::request_startup` re-arms or clears them; `request_shutdown` disarms (from `finish_request`, a worker's request end) |
| `ext/bcmath` | `DEFAULT_SCALE` | request | `bcmath::reset_state` |
| `ext/curl/mod.rs` | `EASY`, `MULTI`, `SHARE` (handle tables) | request | `curl::reset_state` |
| `ext/curl/share.rs` | `PERSISTENT` (php's `CURL_G(persistent_curlsh)`) | thread, as in php | — |
| `ext/date` | `TIMEZONE`, `TZCACHE`, `LAST_ERRORS` | request | `date::reset_state` |
| `ext/date/time_duration.rs` | `CACHE` (php's `duration_cache`: the last `Time\Duration` made) | request | `time_duration::reset_state` via `date::reset_state` |
| `ext/date` | `CALLBACK_PANIC` | call | — |
| `ext/dom/xml_serializer.rs` | `OVERFLOWED` (the serializer stopped at the stack limit) | call | — |
| `ext/dom/html5c/head.c`, `glue.c` | `rhp_css_blank`, `rhp_html5_rust` (the selector being parsed; the handle errors go to) | call | set by each call |
| `ext/fileinfo/hooks.rs` | `HELD` (patterns libmagic holds) | call | emptied as each call returns |
| `ext/gd/mod.rs` | `FT_DEPTH` (how deep the thread is in FreeType calls) | call | — |
| `ext/gd/shim.c`, `ext/gd/sys.rs` | the dlopen'd libgd, its symbol table and php's error method, set when it opens (C and Rust statics) | process, as in php | — (set once, on first use) |
| libgd | its FreeType font cache (global, behind libgd's mutex) | process, emptied per request as in php | `gd::reset_state` (`gdFontCacheShutdown`) |
| `ext/gmp` | `RAND` | request | `gmp::reset_state` |
| `ext/iconv/sys.rs` | `ERRNO` | request | `iconv::reset_state` |
| `ext/iconv/sys.rs` | `THREAD_LOCALE` (a C.UTF-8 `locale_t`) | thread | — |
| `ext/intl/error.rs` | `ERR` (`intl_get_error_*`), `CTOR` (a constructor running) | request | `intl::error_reset` |
| `ext/intl/grapheme.rs` | `GLOBAL` (break iterator, cloned per call) | thread | — |
| `ext/libxml/mod.rs` | `STATE` (errors, stream context, entity loader) | request | `libxml::reset_state` |
| `ext/libxml/mod.rs` | `INSTALLED` (php's handlers set on this thread) | thread | — |
| `ext/libxml/node.rs` | `LOOSE_NS` (namespaces of nodes without a document) | request | `libxml::reset_state` |
| `ext/libxml/ffi.rs` | `FRAMES` (hosts of running libxml2 calls) | call | — |
| `ext/soap/mod.rs` | `GLOBALS` (`SOAP_GLOBAL`: the running call's document, version, class map, type map, features and encoding, the error handler; the method at work; the fault a fatal error became) | request | `soap::reset_state` |
| `ext/soap/encoding.rs` | `REF_MAP` (`SOAP_GLOBAL(ref_map)`), `PROTECTED` (the arrays and objects being encoded) | call | `soap::reset_state` |
| `ext/soap/encoding.rs` | `DEFAULTS` (`php_soap_defEnc`) | thread | — |
| `ext/soap/sdl_cache.rs` | `MEM_CACHE` (`SOAP_GLOBAL(mem_cache)`: the WSDL documents read, as php keeps them across requests) | thread | — |
| `ext/uri/uri_parser_whatwg.rs` | `ARENA` (lexbor's URL parser, its error log and the memory of the request's URLs) | request | `uri::reset_state` |
| `ext/xml` | `LIVE` (parsers, to break their cycles) | request | `xml::reset_state` |
| `ext/zlib/output.rs` | `STATE` (the output compression) | request | `zlib::output::reset_state` |
| `ext/mbstring/settings.rs`, `mbregex.rs` | `STATE` (the settings, read from the ini directives on first use; the regex options, patterns and search) | request | `mbstring::reset_state` |
| `ext/openssl` | `NATIVES` (keys, certificates by object id) | request | `openssl::reset_state` |
| `ext/openssl` | `ERRORS`, `ERRORS_MARK` (`openssl_error_string` ring) | request (php: per worker) | `openssl::reset_state` |
| `ext/openssl` | `PENDING` (an exception thrown mid-call) | call | `openssl::reset_state` |
| `ext/openssl` | `CALLBACK_PANIC` | call | — |
| `ext/openssl/xp_ssl/callbacks.rs` | `OP` (whether the running TLS operation is a handshake, whose callbacks call PHP, or a read or write, whose callbacks are queued) | call | — |
| `ext/openssl` | `CUSTOM_LIBCTX` | thread | — |
| `ext/pdo/persistent.rs` | `PERSISTENT_LIST` (PDO's part of php's `EG(persistent_list)`) | thread, holds no value of a request: the last PDO object that uses a connection drops the statement of `query()` and the driver's callbacks when it is freed, and one freed without a host takes its connection off the list | — |
| `ext/pdo/stmt.rs` | `CURRENT` (the statement objects whose calls run, for `PDORow`) | call | popped as each call returns |
| `ext/readline/mod.rs` | `COMPLETION`, `PREPPED` (the completion and line handler callables), `MATCHES`, `THROWN` | request | `readline::reset_state` |
| `ext/readline/mod.rs` | `HOST` (the host of the builtin libedit runs under) | call | — |
| `ext/readline/mod.rs` | `CUSTOM` (the copies `readline_info()` handed libedit) | thread | — |
| `ext/readline/cli.rs` | `ACTIVE`, `LAST_CHAR`, `PROMPT_STR`, `PAGER`, `PAGER_CMD`, `CANDIDATES` (the interactive shell's; only `php -a` sets them) | thread, for the one request of the shell | — |
| `ext/mysqli/mod.rs` | `GLOBALS` (php's `MyG()`) | request (the last connect error, the report mode, the class of `fetch_object`); thread, as php's persistent list (the free persistent links and the link counts) | `mysqli::reset_state`; links that are not persistent close with their objects |
| `ext/pgsql/mod.rs` | `GLOBALS` (php's `PGG()`) | request (the default link, the connections of the request by their connection string, the tables' and types' names by oid, the class of `pg_fetch_object`); thread, as php's persistent list (the persistent connections and the link counts) | `pgsql::reset_state` |
| `ext/tidy/output.rs` | `CLEAN_OUTPUT` (`TG(clean_output)`) | request | `tidy::output::reset_state` |
| `ext/mysqlnd/mod.rs` | `GLOBALS` (the `mysqlnd.*` settings as last read, with `ini_generation()`) | thread | — (read again when a setting changed) |
| `ext/mysqlnd/statistics.rs` | `GLOBAL_STATS` (`mysqlnd_global_stats`), `COLLECT` (`mysqlnd.collect_statistics`, from `GLOBALS`) | thread (php: process) | — |
| `ext/mysqlnd/alloc.rs` | `COLLECT` (`mysqlnd.collect_memory_statistics`, from `GLOBALS`) | thread | — |
| `ext/sockets` | `LAST_ERROR` (`socket_last_error`) | request (php: per worker) | `sockets::reset_state` |
| `ext/session` | `PS` (php's `PS()` globals: status, id, save handler and its open file, user handler callables, `$_SESSION`'s reference, `in_rfc1867_update`; an upload's progress uses it before RINIT and starts it over; set up on first use, as RINIT would have) | request | `session::reset_state` (RSHUTDOWN, `session::rshutdown`, writes the session first) |
| `ext/session` | `FRAMES` (session calls in progress: the origin their diagnostics name, the exception they hold) | call | emptied as each call returns |

`ERRORS` and the sockets `LAST_ERROR` are module globals php never resets
between requests (GINIT): a php-fpm worker's next request can still read
them. rhp resets them, so each request starts as a fresh php process does.

## rhp-values

| where | static | kind | reset by |
|---|---|---|---|
| `fmt.rs` | `PRECISION`, `SERIALIZE_PRECISION` | request | `fmt::reset_precision` via rhp-builtins' `ini::reset_state` |
| `handles.rs` | `STORE` (the object handles in use and free, and `Due`: what the last releases still have to destruct and give back) | request | `handles::reset_object_ids` (every new `Vm` and its drop) |
| `lib.rs` | `DROPPED_STREAMS` (resources whose last reference went), `ANY_DROPPED` (whether there are any) | request | `reset_dropped_streams` |
| `lib.rs` | `OBJECT_FREE_HOOK` (set by every `Vm::new`) | thread | — |
| `lib.rs` | `WEAK_NOTIFY_HOOK` (php's `zend_weakrefs_notify`; set by every `Vm::new`) | thread | — |
| `lib.rs` | `HT_ITER_ID` (ids of the HashTable iterators) | thread, only grows | — |
| `gc.rs` | `STATE` (the possible roots, the arrays that hold themselves, the thresholds, `gc_status()`'s counts) | request | `gc::reset` |
| `handles.rs` | `STORE` (object handles: the next one and the free ones) | request | `handles::reset_object_ids` |
| `stack.rs` | `BOUNDS` and `CLEAR` (the native stack's base and limit, and where nested runs need not look at them; a fiber switch swaps them) | request | set by `call_stack::init` at request start |
| `stack.rs` | `SPARE` (in `on_fresh`: the native stack that ended last, for the next one needed) | thread | — |
| `mem.rs` | `STATE` (memory counters, limit; the free lists of small blocks; the mapped blocks kept for reuse) | request (counters, limit, mapped blocks); thread (free lists: they hold no values, only unused blocks) | `mem::end_request` in `Vm::new` and `finish_request`, which also trims the lists |
| `phpstr.rs` | `SHARED` (php's one-character strings and the empty one), `DROP_SHARED` (lets go of them when the thread exits) | thread | — |
| `mem.rs` | `CLOSE_BINS` (gives the free lists back when the thread exits) | thread | — |
| `ops.rs` | `CMP_GUARD` (objects being compared) | call | — |
| `ops.rs` | `COMPARING` (arrays being compared) | call | — |
| `ops.rs` | `STACK_OVERFLOWED` (`zend_call_stack_overflowed`, installed by the engine) | thread | — |

## rhp-compiler, rhp-vm, rhp-sapi

| where | static | kind | reset by |
|---|---|---|---|
| compiler `lib.rs` | `COMPILE_ERROR_LINE` (line of the last compile error, read right after) | call | — |
| compiler `lib.rs` | `COMPILE_ERROR_DIAGS` (diagnostics raised before that error, taken right after) | call | — |
| compiler `prelude.rs` | `PRELUDE_CACHE` (the compiled prelude) | thread | — |
| compiler `decl.rs` | `ANON_CLASS_COUNTER` (the number in an anonymous class's name) | thread, only grows | — |
| vm `classes.rs` | `LINKED_PRELUDE`, `PRELUDE_LINKED_ONCE` | thread | — |
| vm `link_cache.rs` | `CACHE` (linked user classes), `NEXT_STAMP`, `STATS`, `STATE_KEYS` (the state digests' key) | thread, as php's inheritance cache | — |
| vm `reflect.rs` | `KEYS` (the key strings of Reflection's descriptor arrays) | thread | — |
| vm `lvalue.rs` | `PATH_DIAGS` (warnings of a cursor walk) | call | `lvalue::reset_path_diags` via `lifecycle::reset_request_state` |
| vm `lvalue.rs` | `STRING_OFFSET_RESULT`, `STRING_OFFSET_OBJECT` (what the last string offset write did), `DEFERRED_WRITE`, `REPLACED` (writes and releases that wait for a path's borrows to end) | call | taken by the caller |
| vm `sites.rs` | `BUILTINS` (how a call of a builtin runs, by the builtin and the call's shape; made of the process's tables only) | thread | — |
| vm `props.rs` | `CLONE_WITH` (the object a `clone()` with properties is writing) | call | — |
| vm `generators.rs` | `FREED`, `LIVE` (handles of generators freed since the last look) | request | `generators::reset_freed` |
| rhp-sapi `cli_server.rs` | `COLOR` (`cli_server.color`) | thread, set when the server starts | — |
| vm `opcache/mod.rs` | `CACHE` (the compiled-script cache) | thread, as opcache's shared memory | `opcache_reset()` |

The harness's `SNAPSHOTS` (tools/rhp-difftest `phpt.rs`) is a per-worker
cache of the phpt runner, not engine state.

rhp-csrc's `crypt_sha256.c` and `crypt_sha512.c` keep a buffer per thread
(`ZEND_TLS`), as in php.

## Process-wide state

Not per thread, so shared by every engine in the process:

- pcntl's signal queue and flags (`ext/pcntl`, atomics written from the
  signal handler). Signal handlers belong to the process; pcntl exists
  only under the CLI and CGI (`main::sapi::is_command_line`).
- The command-line SAPIs' max_execution_time timer (`zend/timeout.rs`:
  `TIMED_OUT`, `SECONDS`, `HARD`, the hard timeout's locator; a process
  interval timer), and the watchdog thread with the deadlines of every
  other SAPI's threads (`WATCHDOG`); a thread's timer flags are never
  freed, and an exited thread's go to the next thread (`FREE_TIMERS`).
- `OnceLock`s and `Once`s that compute something once: the module list,
  the builtin registry, signatures, the process's umask (`virtual_cwd`),
  libxml2's process init and default entity loader, curl's and OpenSSL's
  global init.
- libgd's FreeType font cache is behind a mutex (`ext/gd/mod.rs`
  `FT_CACHE`), so that one request does not shut it down while another
  renders text.
- C libraries' own globals, set once to dispatchers that read the calling
  thread's state (see [`libraries.md`](./libraries.md), *Threading*).
