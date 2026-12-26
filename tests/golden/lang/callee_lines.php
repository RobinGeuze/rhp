<?php
// The line an undefined variable argument is reported on, by what php's
// compiler knows of the function called.
namespace Q {
use Closure;
set_error_handler(function ($n, $m, $f, $l) { global $base; if (preg_match('~variable \$(\w+)~', $m, $r)) echo " $r[1]:", $l - $base; return true; });
function run($name, $c) { global $base; $base = (new \ReflectionFunction($c))->getStartLine(); echo $name; try { $c(); } catch (\Throwable $e) { echo " ", substr(strrchr(get_class($e), "\\") ?: "\\" . get_class($e), 1), ":", $e->getLine() - $base; } echo "\n"; }
function early($x = 0, $y = 0, $z = 0) {}
abstract class Base { private function __construct($x = 0, $y = 0) {} static function make($x = 0, $y = 0) { return 1; } }
class Up { static function up($x = 0, $y = 0) {} }
class K extends Up {
    function __construct($x = 0, $y = 0) {}
    private function priv($x = 0, $y = 0) {}
    final function fin($x = 0, $y = 0) {}
    function open($x = 0, $y = 0) {}
    static function st($x = 0, $y = 0) {}
    private static function hidden($x = 0, $y = 0) {}
    function t0() { $this->priv(
        $a,
        $b
    ); }
    function p0() { $this->priv(
        ?,
        $b
    ); }
    function t1() { $this->fin(
        $a,
        $b
    ); }
    function p1() { $this->fin(
        ?,
        $b
    ); }
    function t2() { $this->open(
        $a,
        $b
    ); }
    function p2() { $this->open(
        ?,
        $b
    ); }
    function t3() { $this->after(
        $a,
        $b
    ); }
    function p3() { $this->after(
        ?,
        $b
    ); }
    function t4() { self::st(
        $a,
        $b
    ); }
    function p4() { self::st(
        ?,
        $b
    ); }
    function t5() { static::st(
        $a,
        $b
    ); }
    function p5() { static::st(
        ?,
        $b
    ); }
    function t6() { K::st(
        $a,
        $b
    ); }
    function p6() { K::st(
        ?,
        $b
    ); }
    function t7() { new self(
        $a,
        $b
    ); }
    function t8() { new static(
        $a,
        $b
    ); }
    function t9() { self::hidden(
        $a,
        $b
    ); }
    function p9() { self::hidden(
        ?,
        $b
    ); }
    function t10() { parent::up(
        $a,
        $b
    ); }
    function p10() { parent::up(
        ?,
        $b
    ); }
    function t11() { self::after(
        $a,
        $b
    ); }
    function p11() { self::after(
        ?,
        $b
    ); }
    function t12() { $this->PRIV(
        $a,
        $b
    ); }
    function p12() { $this->PRIV(
        ?,
        $b
    ); }
    function go() {
        run('$this->private', function () { $this->priv(
            $a,
            $b); });
        run('$this->final', function () { $this->fin(
            $a,
            $b); });
        run('$this->public', function () { $this->open(
            $a,
            $b); });
        run('$this->later', function () { $this->after(
            $a,
            $b); });
        run('self::', function () { self::st(
            $a,
            $b); });
        run('static::', function () { static::st(
            $a,
            $b); });
        run('partial $this->private', function () { $this->priv(
            ?,
            $b); });
        run('partial $this->public', function () { $this->open(
            ?,
            $b); });
    }
    private function after($x = 0, $y = 0) {}
}
(new K)->go();
foreach (get_class_methods('Q\K') as $m) if (preg_match('~^[tp]\d+$~', $m)) run($m, (new K)->$m(...));
run('early', function () { $r = early(
        $a,
        $b
    ); });
run('\\Q\\early', function () { $r = \Q\early(
        $a,
        $b
    ); });
run('late', function () { $r = late(
        $a,
        $b
    ); });
run('\\Q\\late', function () { $r = \Q\late(
        $a,
        $b
    ); });
run('K::st', function () { $r = K::st(
        $a,
        $b
    ); });
run('Late::st', function () { $r = Late::st(
        $a,
        $b
    ); });
run('new K', function () { $r = new K(
        $a,
        $b
    ); });
run('new Late', function () { $r = new Late(
        $a,
        $b
    ); });
run('str_replace', function () { $r = str_replace(
        $a,
        $b, "x"
    ); });
run('\\str_replace', function () { $r = \str_replace(
        $a,
        $b, "x"
    ); });
run('in_array', function () { $r = in_array(
        $a,
        [$b]
    ); });
run('\\in_array', function () { $r = \in_array(
        $a,
        [$b, $c]
    ); });
run('\\array_key_exists', function () { $r = \array_key_exists(
        $a,
        $b
    ); });
run('array_key_exists', function () { $r = array_key_exists(
        $a,
        $b
    ); });
run('\\substr_count', function () { $r = \substr_count(
        $a,
        $b
    ); });
run('substr_count', function () { $r = substr_count(
        $a,
        $b
    ); });
run('\\usort', function () { $r = \usort(
        [$a],
        $b
    ); });
run('named early', function () { $r = \Q\early(
        y: $a,
        x: $b
    ); });
run('named builtin', function () { $r = \str_pad(
        length: $a,
        string: $b
    ); });
run('spread', function () { $r = \Q\early(
        $a,
        ...[$b]
    ); });
run('partial early', function () { $r = \Q\early(
        ?,
        $b
    ); });
run('partial early unqualified', function () { $r = early(
        ?,
        $b
    ); });
run('partial late', function () { $r = \Q\late(
        ?,
        $b
    ); });
run('partial builtin', function () { $r = \str_replace(
        ?,
        $b, "c"
    ); });
run('partial K::st', function () { $r = K::st(
        ?,
        $b
    ); });
run('partial Late::st', function () { $r = Late::st(
        $a,
        ?
    ); });
function late($x = 0, $y = 0) {}
class Late extends Base { function __construct($x = 0, $y = 0) {} static function st($x = 0, $y = 0) {} }
}
