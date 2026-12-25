<?php
// Class names, constants, static properties, instanceof and new at one
// instruction: autoload, first evaluation, visibility, deprecations and the
// class meant stay what they are each time.
ob_start(fn ($out) => str_replace(__DIR__ . '/', '', $out));
spl_autoload_register(function ($c) { echo "[load $c]"; if ($c === 'Late') { eval('class Late { const K = "late"; public static $s = "ls"; }'); } });
function show($f) {
    try { $r = $f(); echo is_object($r) ? get_class($r) : var_export($r, true), "\n"; }
    catch (Throwable $e) { echo get_class($e), ': ', $e->getMessage(), "\n"; }
}
// Never declared, declared on the way, and instanceof, which never loads.
$k = fn () => Late::K; $s = fn () => Late::$s; $n = fn () => new Late; $is = fn ($o) => $o instanceof Late;
$gone = fn () => Gone::K; $isg = fn ($o) => $o instanceof Gone;
foreach ([1, 2] as $_) { show(fn () => $is(new stdClass)); show($gone); show(fn () => $isg(new stdClass)); }
foreach ([1, 2, 3] as $_) { show($k); show($s); show($n); show(fn () => $is(new Late)); show(fn () => $is(new stdClass)); }

interface I {} interface J extends I {}
class X implements J {} class Y extends X {} class Z implements I {} class N {}
function isI($o) { return [$o instanceof I, $o instanceof J, $o instanceof X, $o instanceof Closure, $o instanceof Countable]; }
foreach ([new X, new Y, new Z, new N, fn () => 1, new ArrayObject, null, 5, 'X', [], new X, new Z, new Y] as $o) {
    echo get_debug_type($o) === 'Closure' ? 'Closure' : get_debug_type($o), ' ', json_encode(isI($o)), "\n";
}
$name = 'I';
foreach (['X', 'Y', new Z, 'nope', 'X'] as $c) { var_dump(new Y instanceof $c); }

// self, parent and static in a body several classes run.
class Base { const K = 'base'; public static $s = 'base s'; protected static $t = 'base t';
    static function k() { return [self::K, static::K, self::$s, static::$s, static::$t]; }
    function is($o) { return [$o instanceof self, $o instanceof static]; }
    static function make() { return [get_class(new self), get_class(new static)]; } }
class K1 extends Base { const K = 'k1'; public static $s = 'k1 s'; static function up() { return [parent::K, parent::$s, get_class(new parent), new self instanceof parent]; } }
class K2 extends Base { const K = 'k2'; protected static $t = 'k2 t'; }
foreach ([1, 2] as $_) {
    foreach (['Base', 'K1', 'K2', 'K1', 'Base'] as $c) {
        echo json_encode([$c::k(), $c::make(), (new $c)->is(new K1), (new $c)->is(new Base)]), "\n";
    }
    echo json_encode(K1::up()), "\n"; Base::$s = 'changed'; K1::$s = 5; $rf = &K2::$s; $rf = 'by ref';
}
trait Shared {
    function look($c) { return [$this instanceof self, new (self::class) instanceof self, self::class]; }
    static function secret() { return self::S; }
    static function other() { return V1::S; }
    static function sp() { return V1::$sp; }
    static function mk() { return new V1; }
}
class V1 { use Shared; private const S = 'v1 secret'; private static $sp = 'v1 sp'; private function __construct() {} static function one() { return new self; } }
class V2 { use Shared; private const S = 'v2 secret'; }
foreach ([1, 2] as $_) foreach (['V1', 'V2'] as $c) { show([$c, 'secret']); show([$c, 'other']); show([$c, 'sp']); show([$c, 'mk']); }

// The first evaluation of an initializer, and one that fails.
const DEF = 3;
class E1 { const A = DEF * 2; const B = self::A . UNDEF_YET; public static $s = [DEF, self::A]; public $p = self::A + 1; public static int $un; }
$a = fn () => E1::A; $b = fn () => E1::B; $st = fn () => E1::$s; $un = fn () => E1::$un; $nw = fn () => (new E1)->p;
foreach ([1, 2, 3, 4] as $i) {
    if ($i == 3) define('UNDEF_YET', '!');
    show($a); show($b); show($nw); show($st); show($un);
    if ($i == 3) E1::$un = 8;
}
// Reported each time.
class Dep { #[Deprecated] const OLD = 1; const NEW = 2; }
trait TC { const C = 1; public static $ts = 't'; }
class UTC { use TC; }
enum Suit: string { case H = 'h'; case S = 's'; const Wild = self::S; }
foreach ([1, 2] as $_) {
    show(fn () => Dep::OLD); show(fn () => Dep::NEW); show(fn () => TC::C); show(fn () => UTC::C); show(fn () => TC::$ts); show(fn () => UTC::$ts);
    show(fn () => Suit::H); show(fn () => Suit::Wild->value); show(fn () => X::NOPE); show(fn () => X::$nope);
}
// What cannot be made.
abstract class Ab {} final class Priv { private function __construct() {} static function mk() { return new Priv; } }
class Cnt { public static $n = 0; public $id; function __construct() { $this->id = ++self::$n; } }
foreach ([1, 2] as $_) {
    show(fn () => new Ab); show(fn () => new I); show(fn () => new TC); show(fn () => new Suit); show(fn () => new Closure);
    show(fn () => new Priv); show([Priv::class, 'mk']); show(fn () => new Directory);
    show(fn () => (new Cnt)->id);
}
// A class by another name.
class_alias('Cnt', 'Alias');
show(fn () => (new Alias)->id); show(fn () => Alias::$n); show(fn () => new Cnt instanceof Alias);
