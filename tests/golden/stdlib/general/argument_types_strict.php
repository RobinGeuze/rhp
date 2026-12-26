<?php
// http_build_query() and setlocale() with strict_types on: their
// arguments after the first are checked too.
declare(strict_types=1);
class S { function __toString() { return "C"; } }
function t($f) {
    try {
        var_dump($f());
    } catch (Throwable $e) {
        echo get_class($e), ': ', $e->getMessage(), "\n";
    }
}
t(fn() => http_build_query([1], 5));
t(fn() => http_build_query([1], 'p', 5));
t(fn() => http_build_query([1], 'p', null, '1'));
t(fn() => http_build_query([1], 'p', ';', 1.0));
t(fn() => http_build_query([1, 'a b'], 'p', ';', PHP_QUERY_RFC3986));
t(fn() => setlocale(LC_CTYPE, new S));
t(fn() => setlocale(LC_CTYPE, 'C', new S));
t(fn() => setlocale(LC_CTYPE, true));
t(fn() => setlocale(LC_CTYPE, 'C', false));
t(fn() => setlocale(LC_CTYPE, [new S]));
