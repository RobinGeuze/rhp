<?php
// php 8.6's stream errors: the operation that collects them, the context
// options that say what becomes of them, and what is stored.
ob_start(fn ($out) => str_replace(__DIR__ . '/', '', $out)); // no checkout path in the output

function show(string $what): void {
    echo "-- $what\n";
    foreach (stream_last_errors() as $e) {
        echo '  ', $e->code->name, ' [', $e->wrapperName, '] ', $e->severity, ' ',
            var_export($e->terminating, true), ' | ', $e->message, "\n";
    }
    stream_clear_errors();
}

function ctx(array $o) {
    return stream_context_create(['stream' => $o]);
}

class Wrap {
    public $context;
    public static array $log = [];
    private int $n = 0;
    function stream_open($path, $mode, $options, &$opened) {
        if (str_contains($path, 'nested')) {
            var_dump(@file_get_contents('/nonexistent/inner'));
        }
        return !str_contains($path, 'refuse');
    }
    function stream_read($n) {
        return $this->n++ ? '' : str_repeat('x', $n + 3);
    }
    function stream_eof() {
        return $this->n > 1;
    }
    function stream_stat() {
        return [];
    }
    function url_stat($p, $f) {
        return false;
    }
}
var_dump(stream_wrapper_register('wrap', 'Wrap'));
var_dump(stream_last_errors());

echo "== error mode\n";
fopen('/nonexistent/a', 'r');
show('nothing stored for an exception-less failure');
fopen('/nonexistent/a', 'r', false, ctx(['error_store' => StreamErrorStore::All]));
show('all');
fopen('/nonexistent/a', 'r', false, ctx(['error_store' => StreamErrorStore::NonTerminating]));
show('non-terminating only');

echo "== silent mode\n";
var_dump(fopen('/nonexistent/b', 'r', false, ctx(['error_mode' => StreamErrorMode::Silent])));
show('auto');
fopen('/nonexistent/b', 'r', false, ctx([
    'error_mode' => StreamErrorMode::Silent,
    'error_store' => StreamErrorStore::None,
]));
show('none');

echo "== exception mode\n";
foreach (['/nonexistent/c', 'nosuch://x', 'wrap://refuse', 'wrap://nested-refuse', 'php://nope'] as $url) {
    try {
        fopen($url, 'r', false, ctx(['error_mode' => StreamErrorMode::Exception]));
    } catch (StreamException $e) {
        echo get_class($e), ' ', $e->getCode(), ' ', $e->getMessage(), ' ', count($e->getErrors()), "\n";
        var_dump($e->getErrors()[0]->code);
        var_dump($e->getPrevious()?->getMessage());
    }
    show($url);
}
// an excess read is not terminating: no exception
$f = fopen('wrap://x', 'r', false, ctx(['error_mode' => StreamErrorMode::Exception]));
var_dump(strlen(fread($f, 10)));
show('fread');
fclose($f);

echo "== handler\n";
$h = function (array $errors) {
    foreach ($errors as $e) {
        echo '  handler: ', $e->code->name, ' ', $e->message, "\n";
    }
    return true;
};
var_dump(file_get_contents('/nonexistent/d', false, ctx(['error_handler' => $h])));
show('error mode with a handler');
var_dump(copy('/nonexistent/d', '/nonexistent/e', ctx([
    'error_mode' => StreamErrorMode::Silent,
    'error_handler' => $h,
])));
show('silent mode with a handler');

echo "== options\n";
foreach ([
    ['error_mode' => 'x'],
    ['error_store' => 1],
    ['error_handler' => 'nosuchfunction'],
] as $o) {
    try {
        fopen('/nonexistent/f', 'r', false, ctx($o));
    } catch (Throwable $e) {
        echo get_class($e), ': ', $e->getMessage(), "\n";
    }
}
foreach (['error_mode', 'error_store', 'error_handler', 'other'] as $k) {
    try {
        stream_context_set_default(['stream' => [$k => null]]);
        echo "$k set\n";
    } catch (ValueError $e) {
        echo $e->getMessage(), "\n";
    }
}
stream_context_set_option(ctx([]), 'stream', 'error_mode', 5);
