<?php
ob_start(fn($s) => str_replace(__DIR__ . DIRECTORY_SEPARATOR, '', $s));
// While an exception is pending, the warning of an array among the
// subjects, patterns or replacements reaches no user error handler.
class T { function __toString(): string { throw new Exception('toString'); } }
function t(callable $f): void {
    try {
        var_dump($f());
    } catch (Throwable $e) {
        for (; $e; $e = $e->getPrevious()) {
            echo $e::class, ': ', $e->getMessage(), "\n";
        }
    }
}
$calls = [
    fn() => preg_replace('/a/', 'b', [new T, [1], 'a']),
    fn() => preg_replace('/a/', 'b', [[1], new T, [2]]),
    fn() => preg_replace(['/a/', '/b/'], [new T, [3]], ['ab', 'b']),
    fn() => preg_replace([new T, [1]], 'b', ['a']),
    fn() => preg_filter('/a/', 'b', [new T, [1], 'a']),
    fn() => preg_replace_callback('/a/', fn() => throw new Exception('cb'), ['a', [1], 'a']),
    fn() => preg_replace_callback('/a/', fn() => [1], ['a', 'b']),
    fn() => preg_replace('/a/', 'b', [[1], [2], 'a']),
];
$handlers = [
    'returns true' => function ($n, $m) { echo "handler: $m\n"; return true; },
    'returns false' => function ($n, $m) { echo "handler: $m\n"; return false; },
    'throws' => function ($n, $m) { throw new ErrorException($m); },
];
foreach ($handlers as $name => $h) {
    echo "== $name\n";
    set_error_handler($h);
    array_map('t', $calls);
    restore_error_handler();
}
echo "== handles notices only\n";
set_error_handler($handlers['returns true'], E_NOTICE);
array_map('t', $calls);
