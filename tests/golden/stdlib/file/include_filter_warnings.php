<?php
// Warnings of a filter that runs for an include: named after the include, or
// after the function of the filter that raises them.
ob_start(fn ($s) => str_replace(__FILE__, 'F', $s));
set_include_path('.');
class Keeps extends php_user_filter {}
class Warns extends php_user_filter {
    public function filter($in, $out, &$consumed, bool $closing): int {
        trigger_error('from filter()', E_USER_WARNING);
        echo $undefined;
        hex2bin('a');
        return PSFS_ERR_FATAL;
    }
}
stream_filter_register('keeps', Keeps::class);
stream_filter_register('warns', Warns::class);
$url = fn ($f) => "php://filter/read=$f/resource=" . __FILE__;
function inner($u) {
    return include $u;
}
foreach (['keeps', 'warns', 'string.rot13|keeps'] as $f) {
    echo "== $f\n";
    var_dump(include $url($f), inner($url($f)));
    var_dump(array_map(fn ($u) => include $u, [$url($f)]));
}
try {
    require $url('keeps');
} catch (Error $e) {
    echo get_class($e), ': ', $e->getMessage(), "\n";
}
var_dump(strlen(file_get_contents($url('keeps'))));

// An exception that is pending takes the include's name away.
class Fails extends php_user_filter {
    private $data = \FOO;
}
class Throws extends php_user_filter {
    public function filter($in, $out, &$consumed, bool $closing): int {
        throw new Exception('from filter()');
    }
}
stream_filter_register('fails', Fails::class);
stream_filter_register('throws', Throws::class);
foreach (['fails', 'throws', 'string.toupper|throws'] as $f) {
    foreach ([fn ($u) => include $u, inner(...), 'inner', file_get_contents(...)] as $call) {
        try {
            var_dump($call($url($f)));
        } catch (Throwable $e) {
            echo get_class($e), ': ', $e->getMessage(), "\n";
        }
    }
    try {
        include $url($f);
    } catch (Throwable $e) {
        echo get_class($e), ': ', $e->getMessage(), "\n";
    }
}
