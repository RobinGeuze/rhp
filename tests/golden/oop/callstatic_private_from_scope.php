<?php
// The same with a private method.
ob_start(fn($b) => str_replace(__DIR__ . '/', '', $b));
class P { static function who($x) { return static::class . $x; } static function __callStatic($n, $a) { return "$n(" . implode(',', $a) . ")"; }
  private static function priv($x) { return "priv$x"; }
  function a() { return self::priv(...)(1); } function b() { return array_map(self::priv(...), [1]); } function c() { return self::priv(1); }
  function d() { return static::priv(1); } function e() { return [static::priv(...)(1)]; } function g() { return self::zork(...)(1); }}
class C extends P { }
foreach ([new P, new C] as $o) foreach (['a', 'b', 'c', 'd', 'e', 'g'] as $m) { echo get_class($o), $m, ' '; try { var_dump($o->$m()); } catch (Throwable $e) { echo $e->getMessage(), "\n"; } }
