<?php
ob_start(fn($s) => str_replace(__DIR__ . DIRECTORY_SEPARATOR, '', $s));
// Conversions of array entries happen for each subject, and go on while an
// exception is pending.
class S { function __construct(public string $s) {} function __toString(): string { echo "[{$this->s}]"; return $this->s; } }
class T { function __toString(): string { throw new Exception('toString'); } }
function t(callable $f): void {
    $n = 'unset';
    try {
        var_dump($f($n));
    } catch (Throwable $e) {
        for (; $e; $e = $e->getPrevious()) {
            echo $e::class, ': ', $e->getMessage(), "\n";
        }
    }
    var_dump($n);
    echo preg_last_error_msg(), "\n";
}
$o = new stdClass;
$up = fn($m) => strtoupper($m[0]);

t(function (&$n) { return preg_replace([new S('/a/'), new S('/b/')], [new S('x')], ['ab', 'k' => 'ba'], -1, $n); });
t(function (&$n) use ($o) { return preg_replace([$o, '/b/'], 'x', 'ab', -1, $n); });
t(function (&$n) use ($o) { return preg_replace(['/a/', '/b/'], ['x', $o], ['ab', 'cb'], -1, $n); });
t(function (&$n) use ($o) { return preg_replace('/a/', 'x', ['a', $o, ['l'], 'aa'], -1, $n); });
t(function (&$n) { return preg_replace([['l']], 'x', ['a', 'b'], -1, $n); });
t(function (&$n) { return preg_filter(['/a/', '/zz/'], ['b'], ['a', 'q', 5 => 'za'], -1, $n); });
t(function (&$n) use ($up) { return preg_replace_callback([new S('/a/'), new S('/b/')], $up, ['ab', 'k' => 'ba'], -1, $n); });
t(function (&$n) use ($up, $o) { return preg_replace_callback(['/a/', $o], $up, 'ab', -1, $n); });
t(function (&$n) use ($up, $o) { return preg_replace_callback('/a/', $up, ['a', $o, 'aa', ['l']], -1, $n); });
t(function (&$n) { return preg_replace_callback('/a/', fn() => throw new Exception('cb'), ['aaa', new T, 'aa', ['l'], 'a'], -1, $n); });
t(function (&$n) { return preg_replace_callback('/a/', fn() => throw new Exception('cb'), ['aaa', ['l'], new T, 'a'], -1, $n); });
t(function (&$n) use ($o) { return preg_replace_callback('/a/', fn() => $o, 'aaa', -1, $n); });
t(function (&$n) { return preg_replace_callback('/a/', fn() => ['q'], 'aaa', 2, $n); });
t(function (&$n) use ($up) { return preg_replace_callback(['/a/', 'bad'], $up, ['a', 'b'], -1, $n); });
t(function (&$n) use ($up) { return preg_replace_callback_array(['/a/' => $up, '/b/' => fn() => throw new Exception('cb')], ['ab', 'b', ['l']], -1, $n); });
t(function (&$n) use ($up) { return preg_replace_callback_array(['/a/' => $up, 'bad' => $up], 'ab', -1, $n); });
t(function (&$n) use ($up) { return preg_replace_callback_array(['/a/' => $up, '/b/' => $up], ['ab', 'b', ['l']], -1, $n); });
// A subject that fails counts the matches before the failure.
$bad = ['a', "a\xff", 'aa'];
t(function (&$n) use ($bad) { return preg_replace('/a/u', 'b', $bad, -1, $n); });
t(function (&$n) use ($bad) { return preg_grep('/a/u', $bad); });
t(function (&$n) { return preg_grep('/a/', ['a', 'b', 'ca']); });
t(function (&$n) { return preg_grep('/a/', ['a', new class { function __toString(): string { @preg_match('/a/u', "\xff"); return 'a'; } }]); });
t(function (&$n) { return preg_grep('/(?:\D+|<\d+>)*[!?]/', ['ok!', 'foobar foobar foobar'], PREG_GREP_INVERT); });
