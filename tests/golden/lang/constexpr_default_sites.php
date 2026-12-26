<?php
// Where errors and traces in a parameter's default value point: php evaluates it
// at its ZEND_RECV_INIT, and in a class scope with a file and line override.
ob_start(fn ($out) => str_replace(__DIR__ . "/", "", $out));
class T {
    function __construct($x = 0) {
        debug_print_backtrace();
        echo $u;
    }
}
class M {
    function m(
        $a =
            new T(
                new T
            ),
        $b
            = [1][2] ?? new T,
        $c
            = [1]
              [7]
    ) { debug_print_backtrace(); }
}
function f(
    $a =
        new T(
            new T
        ),
    $c
        = [1]
          [7]
) { }
(new M)->m();
f();
$g = function($a
    = new T) {};
$g();
Closure::bind($g, null, M::class)();
class N { 
  static function mk() { return new self; }
  function q($q =
     UNDEF) {}
  function r($q = M::NOPE,
     $z = 1 +
       NOPE) {}
  function s(int $z = 'a' .
       'b' . self::Z) {}
  const Z = 'q';
}
function hx($e) { echo get_class($e), ' ', $e->getMessage(), ' ', $e->getLine(), "\n", $e->getTraceAsString(), "\n"; }
foreach (['q', 'r', 's'] as $m) try { (new N)->$m(); } catch (Throwable $e) { hx($e); }
try { (new N)->r(1); } catch (Throwable $e) { hx($e); }
spl_autoload_register(function ($c) { echo "load $c\n"; debug_print_backtrace(); echo $und; });
class P { function m($a =
   new Missing) {}
  function k($a = new T([
    'x' => Miss2::B])) {} }
try { (new P)->m(); } catch (Throwable $e) { hx($e); }
