<?php
// php writes the NUL of an anonymous class name as \0 to the error log.
$log = tempnam(sys_get_temp_dir(), 'log');
ini_set('error_log', $log);
ini_set('log_errors', '1');
ini_set('display_errors', '0');
register_shutdown_function(function () use ($log) {
    $s = preg_replace('/^\[[^\]]*\] /m', '', file_get_contents($log));
    unlink($log);
    // The number at the end counts the process's anonymous classes.
    $s = preg_replace('/(\.php:\d+)\$[0-9a-f]+/', '$1\$N', $s);
    echo str_replace(__DIR__ . DIRECTORY_SEPARATOR, '', $s);
    var_dump(str_contains(error_get_last()['message'], "@anonymous\0"));
});
$c = new class { function f() { return $this->u; } };
$c->f();
$c->dyn = 1;
trigger_error("a\0b");
$c->nope();
