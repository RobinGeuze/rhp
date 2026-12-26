<?php
// One `new` instruction, run from several scopes: who may call the
// constructor is decided each time, after the object's class is known.
class Priv {
    private function __construct(public $v = 0) {}
    public static function maker() { return static fn($v) => new Priv($v); }
    public function __destruct() { echo "dtor Priv $this->v\n"; }
    use Makes;
}
class Prot {
    protected function __construct(public $v = 0) {}
    public function __destruct() { echo "dtor Prot $this->v\n"; }
}
class Kid extends Prot { use Makes; }
class Other { use Makes; }
trait Makes {
    static function make(string $c, $v) {
        try {
            $o = new $c($v);
            echo self::class, ' made ', $c, ' ', $o->v, "\n";
        } catch (Error $e) {
            echo $e->getMessage(), "\n";
        }
    }
    static function named($v) {
        try {
            $o = new Priv($v);
            echo self::class, ' made Priv ', $o->v, "\n";
        } catch (Error $e) {
            echo $e->getMessage(), "\n";
        }
    }
    static function named2($v) {
        try {
            $o = new Prot($v);
            echo self::class, ' made Prot ', $o->v, "\n";
        } catch (Error $e) {
            echo $e->getMessage(), "\n";
        }
    }
}
for ($i = 0; $i < 2; $i++) {
    foreach (['Priv', 'Other', 'Kid'] as $from) {
        foreach (['Priv', 'Prot'] as $c) $from::make($c, $i);
        $from::named($i);
        $from::named2($i);
    }
}
$make = function ($v) {
    try {
        return (new Prot($v))->v;
    } catch (Error $e) {
        return $e->getMessage();
    }
};
foreach ([null, 'Prot', 'Other', 'Kid', null] as $s) {
    $f = $s ? Closure::bind($make, null, $s) : $make;
    echo $f(7), "\n";
}
echo Priv::maker()(4)->v, "\n";
// new static and new self through one inherited method.
class Base {
    public $by;
    function __construct($x) { $this->by = static::class . ' ' . self::class . " $x"; }
    static function a($x) { return new static($x); }
    static function b($x) { return new self($x); }
}
class SubA extends Base { function __construct($x, $y = 'dflt') { parent::__construct("$x/$y"); } }
class SubB extends Base {}
class SubC extends Base { public $by = 'none'; function __construct() {} }
for ($i = 0; $i < 2; $i++) {
    foreach (['Base', 'SubA', 'SubB', 'SubC'] as $c) echo get_class($c::a($i)), ' ', $c::a($i)->by, ' | ', $c::b($i)->by, "\n";
}
// The steps of `new` in their order.
spl_autoload_register(function ($c) {
    echo "load $c\n";
    if ($c == 'Late') { eval('class Late { const A = LATE_A; public $p = self::A; private function __construct() {} function __destruct() { echo "never"; } }'); }
});
abstract class Abs {} interface Ifc {} enum En { case A; } trait Tr {}
function kinds() {
    foreach (['Abs', 'Ifc', 'En', 'Tr', 'Missing', 'Late', 'Late', 'Closure', 'Generator'] as $c) {
        if ($c == 'Late' && !defined('LATE_A') && class_exists('Late', false)) define('LATE_A', 1);
        try { new $c(print("arg\n")); } catch (Error $e) { echo get_class($e), ': ', $e->getMessage(), "\n"; }
    }
}
kinds();
kinds();
