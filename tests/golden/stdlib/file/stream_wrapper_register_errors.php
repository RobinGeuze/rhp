<?php
// The messages and codes of user wrappers, and of registering them.
ob_start(fn ($out) => str_replace(__DIR__ . '/', '', $out)); // no checkout path in the output

class Bare {
    public $context;
    function stream_open($p, $m, $o, &$op) {
        return true;
    }
}
class Bad extends Bare {
    function stream_read($n) {
        return 'abc';
    }
    function stream_write($d) {
        return strlen($d) + 4;
    }
    function stream_seek($o, $w) {
        return false;
    }
    function dir_opendir($p, $o) {
        return false;
    }
}
abstract class Abs {
}
interface Ifc {
}
enum En {
}
function attempt(callable $f): void {
    try {
        var_dump($f());
    } catch (Throwable $e) {
        echo get_class($e), ': ', $e->getMessage(), "\n";
    }
}
function show(): void {
    foreach (stream_last_errors() as $e) {
        echo '  ', $e->code->name, ' [', $e->wrapperName, '] ', $e->severity, ' ',
            var_export($e->terminating, true), ' ', $e->message, "\n";
    }
    stream_clear_errors();
}
attempt(fn() => stream_wrapper_register('a', 'NoSuch'));
attempt(fn() => stream_wrapper_register('a', "No\0Such"));
attempt(fn() => stream_wrapper_register('a', 'Ifc'));
attempt(fn() => stream_wrapper_register('bare', 'Bare'));
attempt(fn() => stream_wrapper_register('bare', 'Bare'));
attempt(fn() => stream_wrapper_register('b d', 'Bare'));
attempt(fn() => stream_wrapper_register('bad', 'Bad'));
attempt(fn() => stream_wrapper_register('abs', 'Abs'));
attempt(fn() => stream_wrapper_register('en', 'En'));
attempt(fn() => stream_wrapper_unregister('nosuch'));
attempt(fn() => stream_wrapper_restore('nosuch'));
attempt(fn() => stream_wrapper_restore('bare'));
attempt(fn() => stream_wrapper_restore('file'));

$c = stream_context_create(['stream' => [
    'error_mode' => StreamErrorMode::Silent,
    'error_store' => StreamErrorStore::All,
]]);
foreach (['bare', 'bad'] as $w) {
    echo "== $w\n";
    foreach (['none' => null, 'silent' => $c] as $k => $x) {
        echo "-- $k\n";
        $f = fopen("$w://x", 'r+', false, $x);
        attempt(fn() => fread($f, 2));
        show();
        attempt(fn() => fwrite($f, 'abc'));
        show();
        attempt(fn() => fseek($f, 100));
        show();
        attempt(fn() => feof($f));
        show();
        attempt(fn() => ftruncate($f, 1));
        show();
        attempt(fn() => flock($f, LOCK_SH));
        show();
        attempt(fn() => fstat($f));
        show();
        attempt(fn() => stream_set_blocking($f, true));
        show();
        attempt(fn() => fclose($f));
        show();
        attempt(fn() => unlink("$w://x", $x));
        show();
        attempt(fn() => rename("$w://x", "$w://y", $x));
        show();
        attempt(fn() => mkdir("$w://x", 0777, false, $x));
        show();
        attempt(fn() => rmdir("$w://x", $x));
        show();
        attempt(fn() => opendir("$w://x", $x));
        show();
        attempt(fn() => touch("$w://x"));
        show();
        attempt(fn() => filesize("$w://x"));
        show();
        attempt(fn() => is_file("$w://x"));
        show();
    }
}
