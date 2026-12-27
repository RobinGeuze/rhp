<?php
// php_request_shutdown: the shutdown functions, then the autoloaders go
// after the output is ended, and what only their closures hold goes with
// them, before the open resources are closed.
class W
{
    public $context;
    private $path;
    function stream_open($path, $mode, $options, &$opened) { $this->path = $path; return true; }
    function stream_write($data) { return strlen($data); }
    function stream_flush() { return true; }
    function stream_close() { echo "close $this->path ", str_ends_with($this->path, 'shutdown') && class_exists('Missing') ? '' : 'no class', "\n"; }
}
class D
{
    function __construct(private string $name) {}
    function __destruct() { echo "destruct $this->name\n"; }
}
stream_wrapper_register('ww', 'W');
(function () {
    $s = fopen('ww://shutdown', 'w');
    register_shutdown_function(function () use ($s) { echo "shutdown function\n"; });
    $s = fopen('ww://autoload', 'w');
    $d = new D('held by the autoloader');
    spl_autoload_register(function ($class) use ($s, $d) { echo "load $class\n"; });
})();
class_exists('Early');
$g = fopen('ww://global', 'w');
echo "end\n";
