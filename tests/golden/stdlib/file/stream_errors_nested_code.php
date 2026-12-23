<?php
// PHP code that runs inside a stream function: which function reports what,
// when, and in what order.
function no_path($out) { return str_replace(__DIR__ . '/', '', $out); }
ob_start('no_path'); // no checkout path in the output
set_include_path('.');
class W {
    public $context;
    function __destruct() { echo "~W\n"; opendir('/nope-dtor'); }
    function stream_open($path, $mode, $options, &$opened) {
        if (str_contains($path, 'inc')) { include '/nope-include'; }
        if (str_contains($path, 'auto')) { var_dump(class_exists('Nope')); }
        if (str_contains($path, 'exit')) { opendir('/nope-exit'); exit("bye\n"); }
        return !str_contains($path, 'bad');
    }
    function stream_read($n) { return ''; }
    function stream_eof() { return true; }
    function stream_stat() { return []; }
    function stream_flush() { return true; }
    function stream_write($data) {
        if ($data === 'throw') { throw new Exception('from stream_write'); }
        return strlen($data) + 5;
    }
}
class S {
    function __toString() {
        echo "__toString\n";
        fclose(fopen('php://memory', 'r'));
        fopen('/nope-fopen', 'r');
        opendir('/nope-opendir');
        return 'abc';
    }
}
stream_wrapper_register('ww', 'W');

echo "# __toString of an element\n";
file_put_contents('ww://a', ['aa', new S, 'b']);
echo "# __toString of an argument: the operation has not begun\n";
unlink(new S);
echo "# output callback\n";
ob_start(function ($out) { opendir('/nope-callback'); fclose(fopen('php://memory', 'r')); return $out; }, 1);
readfile(__DIR__ . '/stream_errors_nested_code.inc');
ob_end_flush();
echo "# error handler\n";
set_error_handler(function ($no, $msg) {
    echo "[$msg]\n";
    if (str_contains($msg, 'wrapper "nosuch"')) { opendir('/nope-handler'); }
    return true;
});
fopen('nosuch://x', 'r');
echo "# error handler, after the operation\n";
restore_error_handler();
set_error_handler(function ($no, $msg) {
    echo "[$msg]\n";
    if (str_contains($msg, 'Unable to connect')) { opendir('/nope-handler'); }
    return true;
});
@stream_socket_client('unix:///nope/sock');
restore_error_handler();

echo "# include and autoload\n";
spl_autoload_register(function ($class) { include "/nope/$class.php"; });
fopen('ww://inc', 'r');
fopen('ww://auto', 'r');
$ctx = stream_context_create(['stream' => ['error_mode' => StreamErrorMode::Exception]]);
try {
    fopen('ww://inc', 'r', false, $ctx);
} catch (StreamException $e) {
    foreach ($e->getErrors() as $err) {
        echo $err->code->name, ' ', $err->wrapperName, ': ', $err->message, "\n";
    }
}

echo "# the wrapper's destructor\n";
foreach (['unlink', 'mkdir', 'rmdir', 'touch', 'file_exists', 'filesize', 'opendir'] as $f) {
    echo "- $f\n";
    $f('ww://a');
}
echo "- fopen\n";
fopen('ww://bad', 'r');
echo "- file_get_contents\n";
file_get_contents('ww://a');
echo "- fclose\n";
$f = fopen('ww://a', 'r');
fclose($f);
echo "- unset\n";
$f = fopen('ww://a', 'r');
unset($f);

echo "# an exception of stream_write\n";
foreach (['throw', ['a', 'throw', 'b']] as $data) {
    try {
        var_dump(file_put_contents('ww://a', $data));
    } catch (Exception $e) {
        echo $e->getMessage(), "\n";
    }
}

echo "# exit\n";
register_shutdown_function(function () { echo "shutdown\n"; });
fopen('ww://exit', 'r');
