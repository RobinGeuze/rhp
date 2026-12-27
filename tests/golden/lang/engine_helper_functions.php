<?php
// rhp's prelude classes call engine helpers named `__…`. php has no such
// functions, so user code can neither see nor reach any of them, by any path.
$helpers = [
    '__uri_check_validation_errors', '__uri_construct', '__uri_debug_info', '__uri_equals', '__uri_parse', '__uri_read', '__uri_rfc3986', '__uri_rfc3986_build',
    '__uri_rfc3986_validate', '__uri_to_string', '__uri_unserialize', '__uri_whatwg', '__uri_whatwg_build', '__uri_whatwg_validate', '__uri_with',
    '__bcmath_number', '__closure_bind', '__closure_current', '__closure_from_callable', '__collator', '__date',
    '__directory_handle', '__directory_op', '__dom', '__dom_prop', '__exception_trace_string', '__fiber', '__finfo', '__generator',
    '__gmp_construct', '__gmp_serialize', '__gmp_unserialize', '__hash_context_final', '__hash_context_load', '__hash_context_new', '__hash_context_serialize', '__hash_context_unserialize', '__hash_context_update', '__hash_digest', '__hash_hmac_key', '__internal_iterator', '__io_poll', '__io_poll_context', '__io_poll_watcher', '__openssl_session', '__time_duration', '__weakmap', '__weakref',
    '__hash_init_options', '__hash_key_free', '__hash_key_guard', '__locale', '__normalizer', '__numfmt', '__object_properties_load', '__pdo', '__pdo_row', '__pdo_sqlite', '__pdo_stmt', '__phar_archive', '__phar_entry', '__phar_static', '__random_engine',
    '__randomizer', '__reflect', '__reflect_ext',
    '__reflect_get_prop', '__reflect_invoke', '__reflect_new_instance_noctor',
    '__reflect_set_prop', '__serialize_destroy', '__serialize_init', '__session_handler', '__soap', '__spl_array_append', '__spl_array_child', '__spl_array_copy', '__spl_array_count', '__spl_array_current', '__spl_array_debug_info', '__spl_array_exists', '__spl_array_flags', '__spl_array_get', '__spl_array_iterator', '__spl_array_iterator_class', '__spl_array_key', '__spl_array_lock', '__spl_array_next', '__spl_array_put', '__spl_array_restore', '__spl_array_rewind', '__spl_array_seek', '__spl_array_set', '__spl_array_sort', '__spl_array_state', '__spl_array_unserialize', '__spl_array_unset', '__spl_array_valid', '__spl_class_arg', '__spl_deprecated',
    '__spl_dll_add', '__spl_dll_current', '__spl_dll_end', '__spl_dll_flags',
    '__spl_dll_get', '__spl_dll_list', '__spl_dll_move', '__spl_dll_next',
    '__spl_dll_pop', '__spl_dll_push', '__spl_dll_rewind', '__spl_dll_set',
    '__spl_dll_shift', '__spl_dll_unset', '__spl_dll_unshift',
    '__spl_heap_current', '__spl_heap_elements', '__spl_heap_extract',
    '__spl_heap_insert', '__spl_heap_next', '__spl_heap_top',
    '__spl_storage_attach', '__spl_storage_detach', '__spl_storage_get',
    '__spl_storage_has', '__spl_storage_mutating', '__spl_storage_step', '__spl_fcc', '__spl_fgetcsv',
    '__spl_fixedarray_construct', '__spl_fixedarray_exists', '__spl_fixedarray_from_array', '__spl_fixedarray_get',
    '__spl_fixedarray_iterator', '__spl_fixedarray_serialize', '__spl_fixedarray_set', '__spl_fixedarray_set_size',
    '__spl_fixedarray_to_array', '__spl_fixedarray_unserialize', '__spl_fixedarray_unset', '__spl_fixedarray_wakeup', '__spl_not_array', '__spl_realpath', '__spl_user_props', '__spl_warning', '__sqlite3',
    '__stdext_deprecated', '__stdext_warning', '__sxe', '__sxe_prop',
    '__throwable_string', '__token_list', '__unserialize_destroy', '__unserialize_init', '__unserialize_value', '__xml_fn', '__xmlwriter',
    '__xmlwriter_fn', '__xmlwriter_to', '__xr', '__xr_prop', '__xsl', '__xsl_write_property', '__zip',
    '__zip_prop', '__zpp_arg',
    '__breakiter', '__cpbiter', '__datefmt', '__datepatgen', '__intlcal', '__intlchar', '__intlgregcal',
    '__intliter', '__intltz', '__listfmt', '__rangefmt', '__msgfmt', '__partsiter', '__rbbiter', '__resbundle', '__spoof',
    '__translit', '__uconv',
    '__pcntl_qos',
    '__spl_fopen', '__spl_no_fclose', '__spl_iterator_dtor', '__spl_can_truncate', '__spl_path_arg', '__spl_readlink', '__spl_scandir',
    '__mysqli__autocommit', '__mysqli__begin_transaction', '__mysqli__change_user',
    '__mysqli__character_set_name', '__mysqli__close', '__mysqli__commit', '__mysqli__connect',
    '__mysqli__construct', '__mysqli__debug', '__mysqli__dump_debug_info',
    '__mysqli__escape_string', '__mysqli__execute_query', '__mysqli__get_charset',
    '__mysqli__get_client_info', '__mysqli__get_connection_stats', '__mysqli__get_server_info',
    '__mysqli__get_warnings', '__mysqli__init', '__mysqli__kill', '__mysqli__more_results',
    '__mysqli__multi_query', '__mysqli__next_result', '__mysqli__options', '__mysqli__ping',
    '__mysqli__poll', '__mysqli__prepare', '__mysqli__query', '__mysqli__quote_string',
    '__mysqli__real_connect', '__mysqli__real_escape_string', '__mysqli__real_query',
    '__mysqli__reap_async_query', '__mysqli__refresh', '__mysqli__release_savepoint',
    '__mysqli__rollback', '__mysqli__savepoint', '__mysqli__select_db', '__mysqli__set_charset',
    '__mysqli__set_opt', '__mysqli__ssl_set', '__mysqli__stat', '__mysqli__stmt_init',
    '__mysqli__store_result', '__mysqli__thread_safe', '__mysqli__use_result',
    '__mysqli_read_property', '__mysqli_result__close', '__mysqli_result__construct',
    '__mysqli_result__data_seek', '__mysqli_result__fetch_all', '__mysqli_result__fetch_array',
    '__mysqli_result__fetch_assoc', '__mysqli_result__fetch_column',
    '__mysqli_result__fetch_field_direct', '__mysqli_result__fetch_field',
    '__mysqli_result__fetch_fields', '__mysqli_result__fetch_object', '__mysqli_result__fetch_row',
    '__mysqli_result__field_seek', '__mysqli_result__free_result', '__mysqli_result__free',
    '__mysqli_result__getiterator', '__mysqli_sql_exception__getsqlstate',
    '__mysqli_stmt__attr_get', '__mysqli_stmt__attr_set', '__mysqli_stmt__bind_param',
    '__mysqli_stmt__bind_result', '__mysqli_stmt__close', '__mysqli_stmt__construct',
    '__mysqli_stmt__data_seek', '__mysqli_stmt__execute', '__mysqli_stmt__fetch',
    '__mysqli_stmt__free_result', '__mysqli_stmt__get_result', '__mysqli_stmt__get_warnings',
    '__mysqli_stmt__more_results', '__mysqli_stmt__next_result', '__mysqli_stmt__num_rows',
    '__mysqli_stmt__prepare', '__mysqli_stmt__reset', '__mysqli_stmt__result_metadata',
    '__mysqli_stmt__send_long_data', '__mysqli_stmt__store_result', '__mysqli_warning__construct',
    '__mysqli_warning__next', '__mysqli_write_property', '__pdo_mysql',
    '__pdo_pgsql', '__tidy____construct', '__tidy__body', '__tidy__cleanrepair', '__tidy__diagnose', '__tidy__getconfig', '__tidy__gethtmlver',
    '__tidy__getopt', '__tidy__getoptdoc', '__tidy__getrelease', '__tidy__getstatus', '__tidy__head', '__tidy__html', '__tidy__isxhtml', '__tidy__isxml',
    '__tidy__parsefile', '__tidy__parsestring', '__tidy__repairfile', '__tidy__repairstring', '__tidy__root', '__tidynode__getnextsibling',
    '__tidynode__getparent', '__tidynode__getprevioussibling', '__tidynode__haschildren', '__tidynode__hassiblings', '__tidynode__isasp',
    '__tidynode__iscomment', '__tidynode__ishtml', '__tidynode__isjste', '__tidynode__isphp', '__tidynode__istext',
];

function attempt(callable|string $f): string
{
    try {
        $f();
        return 'reached';
    } catch (Throwable $e) {
        return get_class($e) . ': ' . $e->getMessage();
    }
}

$defined = get_defined_functions();
$defined = array_merge($defined['internal'], $defined['user']);
$leaks = 0;
foreach ($helpers as $n) {
    $undefined = "Error: Call to undefined function $n()";
    $badCallback = "function \"$n\" not found or invalid function name";
    $checks = [
        'function_exists' => [function_exists($n), false],
        'is_callable' => [is_callable($n), false],
        'get_defined_functions' => [in_array($n, $defined, true), false],
        'ReflectionFunction' => [
            attempt(fn() => new ReflectionFunction($n)),
            "ReflectionException: Function $n() does not exist",
        ],
        'dynamic call' => [attempt(fn() => $n()), $undefined],
        'dynamic spread call' => [attempt(fn() => $n(...[1])), $undefined],
        'call_user_func' => [
            attempt(fn() => call_user_func($n)),
            "TypeError: call_user_func(): Argument #1 (\$callback) must be a valid callback, $badCallback",
        ],
        'Closure::fromCallable' => [
            attempt(fn() => Closure::fromCallable($n)),
            "TypeError: Failed to create closure from callable: $badCallback",
        ],
        'direct call' => [attempt(fn() => eval("$n();")), $undefined],
        'qualified call' => [attempt(fn() => eval("\\$n(1, 2);")), $undefined],
        'spread call' => [attempt(fn() => eval("$n(...[1]);")), $undefined],
        'named-argument call' => [attempt(fn() => eval("$n(x: 1);")), $undefined],
        'namespaced call' => [
            attempt(fn() => eval("namespace Ns; $n();")),
            "Error: Call to undefined function Ns\\$n()",
        ],
        'first-class callable' => [attempt(fn() => eval("$n(...);")), $undefined],
        'namespaced first-class callable' => [
            attempt(fn() => eval("namespace Ns; $n(...);")),
            "Error: Call to undefined function Ns\\$n()",
        ],
    ];
    foreach ($checks as $what => [$got, $want]) {
        if ($got !== $want) {
            $leaks++;
            echo "$n: $what: ", var_export($got, true), "\n";
        }
    }
}
echo count($helpers), " helpers, $leaks leaks\n";

// A user function may still use the prefix.
function __mine(int $x) { return $x * 2; }
$f = __mine(...);
echo $f(21), " ", var_export(function_exists('__mine'), true), "\n";
echo (strlen(...))('abcd'), "\n";

// In a namespace, `f(...)` finds `Ns\f` first, even when another file
// declares it, then the global `f`.
eval('namespace Ns2; function __xml_fn() { return "Ns2 user"; }');
$f = eval('namespace Ns2; return __xml_fn(...);');
echo (new ReflectionFunction($f))->getName(), ": ", $f(), "\n";
$f = eval('namespace Ns2; return __MINE(...);');
echo (new ReflectionFunction($f))->getName(), ": ", $f(4), "\n";
echo attempt(fn() => eval('namespace Ns2; __XMLWRITER(...);')), "\n";
