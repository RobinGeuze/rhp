<?php
// Everything that opens a file the way include does takes regular files only.
set_error_handler(function ($no, $msg) {
    // (what follows is an errno left from an earlier call)
    echo "[$no] ", preg_replace(['/(open stream): .*/', '/ \(include_path=.*/'], ['$1', ''], $msg), "\n";
    return true;
});
foreach (['/dev/null', 'file:///dev/zero', __DIR__] as $i => $path) {
    echo "--- $i\n";
    foreach ([
        fn() => include $path, fn() => include_once $path, fn() => require $path,
        fn() => highlight_file($path), fn() => php_strip_whitespace($path), fn() => parse_ini_file($path),
    ] as $f) {
        try {
            ob_start();
            $r = $f();
            echo str_replace(__DIR__, 'DIR', ob_get_clean());
            var_dump($r);
        } catch (Throwable $e) {
            echo str_replace(__DIR__, 'DIR', ob_get_clean());
            echo get_class($e), ': ', str_replace(__DIR__, 'DIR', strstr($e->getMessage(), ' (', true)), "\n";
        }
    }
}
