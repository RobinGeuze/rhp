<?php
// posix_isatty(), posix_ttyname() and posix_fpathconf() parse int|resource
// themselves: warnings for the first two, a TypeError for the last.
ob_start(fn ($out) => str_replace(__DIR__ . '/', '', $out));

function show(callable $f): void
{
    try {
        var_dump($f());
    } catch (Throwable $e) {
        echo $e::class, ': ', $e->getMessage(), "\n";
    }
}

$closed = fopen('/dev/null', 'r');
fclose($closed);
$values = [
    'memory stream' => fopen('php://memory', 'r'),
    'context' => stream_context_create(),
    'closed stream' => $closed,
    '-1' => -1,
    '5.5' => '5.5',
    '5x' => '5x',
    'x' => 'x',
    'array' => [],
    'null' => null,
    '1e30' => 1e30,
    'object' => new stdClass,
];
foreach ($values as $name => $value) {
    echo "== $name\n";
    show(fn () => posix_isatty($value));
    // (a type that posix_ttyname() converts could name a terminal)
    if (!in_array($name, ['5x', 'x', 'array', 'null', 'object'], true)) {
        show(fn () => posix_ttyname($value));
    }
    if ($name !== 'null' && $name !== '5.5') {
        show(fn () => posix_fpathconf($value, POSIX_PC_PATH_MAX));
    }
}

echo "== an error handler that throws\n";
set_error_handler(function (int $type, string $message) {
    throw new Exception($message);
});
foreach ([null, 'x', -1] as $value) {
    show(fn () => posix_isatty($value));
    show(fn () => posix_ttyname($value));
}
// (and the error is set all the same)
posix_kill(99999999, 0);
$before = posix_get_last_error();
foreach (['posix_isatty', 'posix_ttyname', 'posix_fpathconf'] as $f) {
    posix_kill(99999999, 0);
    show(fn () => $f(-1, ...($f === 'posix_fpathconf' ? [POSIX_PC_PATH_MAX] : [])));
    var_dump(posix_get_last_error() === $before, posix_strerror(posix_get_last_error()));
}
