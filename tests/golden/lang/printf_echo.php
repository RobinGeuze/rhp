<?php
// printf() with a constant format of %s, %d and %% is an echo: no printf()
// frame, the values converted before anything prints.
set_error_handler(function ($n, $m, $f, $l) { echo "[$m] ", basename($f), ":$l\n"; return true; });
function frames(array $t) { return implode(' ', array_map(fn($f) => preg_replace('~/\S*/~', '', $f['function']) . ':' . ($f['line'] ?? '?'), $t)); }
class S { function __toString() { echo '<', frames(debug_backtrace()), '>'; return "S"; } }
class T { function __toString() { throw new Exception("t"); } }
var_dump(printf("abc"), printf("%s-%d%%\n", new S, "12"), printf(""), printf("%s", "héé"), printf("%d", 1.7), printf("%%"), printf("%s\n", null));
printf("%s\n", new S); $x = printf("a%sb\n", new S); echo $x, "\n";
try { printf("%s", new T); } catch (Exception $e) { echo frames($e->getTrace()), "\n"; }
try { printf("%s %s", 1); } catch (Error $e) { echo $e->getMessage(), "\n", frames($e->getTrace()), "\n"; }
printf("%05.1f %s\n", 1.25, new S);
printf("%s\n", [1]);
$f = 'x%s'; printf($f, 1); echo "\n";
printf("%'.10d|%s\n", 42, 'a');
const F = "k%s\n"; printf(F, 3); printf(5); printf(PHP_EOL);
function a() { return printf("in %s\n", __FUNCTION__); } echo a();
ob_start(fn($b) => strrev($b)); echo printf("%s!", "abc"); ob_end_flush(); echo "\n";
echo @printf("%s", $undef), "\n"; printf("%s|\n", $undef2);

// is_long(), is_integer(), is_double() and doubleval() are ordinary calls.
$s = 'is_long'; var_dump($s(1), is_long(1), is_integer("1"), is_double(1.0), doubleval("1.5"), \is_long(...)(1));
set_error_handler(function ($n, $m) { echo "[$m] ", frames(debug_backtrace()), "\n"; return true; });
var_dump(doubleval(new stdClass), floatval(new stdClass));
