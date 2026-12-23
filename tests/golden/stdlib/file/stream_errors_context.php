<?php
// Which context a stream error is reported on, and the $context parameters
// php 8.6 added to stream_select(), stream_copy_to_stream(),
// stream_socket_pair() and stream_is_local().
ob_start(fn ($out) => str_replace(__DIR__ . '/', '', $out)); // no checkout path in the output

function show(string $what): void {
    echo "-- $what\n";
    foreach (stream_last_errors() as $e) {
        echo '  ', $e->code->name, ' [', $e->wrapperName, '] ', $e->message, "\n";
    }
    stream_clear_errors();
}
function attempt(callable $f): void {
    try {
        var_dump($f());
    } catch (Throwable $e) {
        do {
            echo get_class($e), ': ', $e->getMessage(), "\n";
        } while ($e = $e->getPrevious());
    }
}
$silent = stream_context_create(['stream' => ['error_mode' => StreamErrorMode::Silent]]);
$throws = stream_context_create(['stream' => ['error_mode' => StreamErrorMode::Exception]]);
$file = fopen(__FILE__, 'r');
$mem = fopen('php://memory', 'w+');

echo "== a wrong \$context\n";
$r = [$file];
$n = null;
foreach (['x', 1, $file] as $c) {
    attempt(function () use ($r, $n, $c) {
        return stream_select($r, $n, $n, 0, 0, $c);
    });
    attempt(fn() => stream_copy_to_stream($file, $mem, 5, 0, $c));
    attempt(fn() => is_array(stream_socket_pair(STREAM_PF_UNIX, STREAM_SOCK_STREAM, 0, $c)));
    attempt(fn() => stream_is_local('http://example.com', $c));
    attempt(fn() => stream_is_local($file, $c));
}
var_dump(ftell($mem));

echo "== the call's context\n";
foreach (['silent' => $silent, 'exception' => $throws, 'none' => null] as $k => $c) {
    attempt(function () use ($mem, $n, $c) {
        $r = [$mem];
        return stream_select($r, $n, $n, 0, 0, $c);
    });
    show($k);
}

echo "== the stream's context\n";
$ro = fopen(__FILE__, 'r', false, $silent);
var_dump(fwrite($ro, 'x'));
show('attached when opened');
$ro = fopen(__FILE__, 'r');
var_dump(fwrite($ro, 'x'));
show('none');
var_dump(stream_context_set_option($ro, 'stream', 'error_mode', StreamErrorMode::Silent));
var_dump(fwrite($ro, 'x'));
show('set on the stream');
// the default context is another one
var_dump(stream_context_get_options(stream_context_get_default()));
$other = fopen(__FILE__, 'r');
var_dump(fwrite($other, 'x'));
var_dump(stream_context_get_options($other));
var_dump(array_keys(stream_context_get_options($ro)['stream']));
$one = stream_context_create(['http' => ['method' => 'POST']]);
$s = fopen(__FILE__, 'r', false, $one);
stream_context_set_option($s, 'http', 'timeout', 5);
var_dump(stream_context_get_options($one));
attempt(fn() => stream_context_get_options(opendir(__DIR__)));
attempt(function () use ($mem) {
    fclose($mem);
    return stream_context_get_options($mem);
});

echo "== select()\n";
class Cast {
    public $context;
    function stream_open($p, $m, $o, &$op) {
        return true;
    }
    function stream_eof() {
        return true;
    }
}
stream_wrapper_register('cast', 'Cast');
attempt(function () use ($n, $silent) {
    $r = [fopen('cast://x', 'r')];
    return stream_select($r, $n, $n, 0, 0, $silent);
});
show('select');
attempt(function () use ($n, $throws) {
    $r = [fopen('cast://x', 'r')];
    return stream_select($r, $n, $n, 0, 0, $throws);
});
show('select');
