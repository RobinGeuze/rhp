<?php
// self::undefined() and P::undefined() on an object without __call() go to __callStatic().
ob_start(fn($b) => str_replace(__DIR__ . '/', '', $b));
class P { static function __callStatic($n, $a) { return "$n(" . implode(',', $a) . ")"; }
  function a() { return self::zork(1); } function b() { return self::zork(...)(1); } function c() { return array_map(self::zork(...), [1]); } function d() { return P::zork(...)(1); } function e() { return call_user_func('P::zork', 1); } function f() { return 1 |> self::zork(...); } function g() { return array_map('self::zork', [1]); } }
foreach (['a', 'b', 'c', 'd', 'e', 'f'] as $m) { echo $m, ' '; try { var_dump((new P)->$m()); } catch (Throwable $e) { echo $e->getMessage(), "\n"; } }
