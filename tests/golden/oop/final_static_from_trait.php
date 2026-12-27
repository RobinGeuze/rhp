<?php
// A final static property is not overridden by one a trait brings.
ob_start(fn ($out) => str_replace(__DIR__ . '/', '', $out));
class A { public static $n = 1; final public static $a = 1; }
trait N { public static $n = 2; }
if (true) { class C extends A { use N; } }
echo C::$n, A::$n, "\n";
trait T { public static $a = 1; }
if (true) { class B extends A { use T; } }
echo "not reached\n";
