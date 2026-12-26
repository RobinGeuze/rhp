<?php
// static::, self:: and parent:: through one inherited method, for several
// classes: the called class is kept, also through callbacks and closures.
class A {
    static function who() { return 'A:' . static::class; }
    static function viaStatic() { return static::who() . '|' . self::who() . '|' . static::class; }
    static function viaClosure() { return (static fn() => static::who() . '/' . self::who())(); }
    static function viaMap() { return implode(',', array_map(fn($x) => $x . static::class, ['x', 'y'])); }
    static function viaCallable() { return implode(',', array_map([static::class, 'who'], [])) . call_user_func('static::who' === 0 ? '' : [static::class, 'who']); }
    function inst() { return static::who() . '|' . static::class . '|' . static::peer(); }
    function peer() { return get_class($this); }
}
class B extends A { static function who() { return 'B:' . static::class . '<' . parent::who() . '>'; } }
class C extends A {}
class D extends B { static function viaStatic() { return 'D[' . parent::viaStatic() . ']'; } function peer() { return 'D' . parent::peer(); } }
for ($i = 0; $i < 2; $i++) {
    foreach (['A', 'B', 'C', 'D'] as $c) {
        echo $c::viaStatic(), ' ', $c::viaClosure(), ' ', $c::viaMap(), ' ', $c::viaCallable(), ' ', (new $c)->inst(), "\n";
    }
}
// An instance method called statically: with a matching $this, and without.
class P { public $n = 'p'; function m() { return $this->n; } static function s() { try { return static::m(); } catch (Error $e) { return $e->getMessage(); } } function i() { return static::s() . ' ' . P::m(); } }
class Q extends P { public $n = 'q'; }
class R { public $n = 'r'; function t() { try { return P::m(); } catch (Error $e) { return $e->getMessage(); } } }
for ($i = 0; $i < 2; $i++) {
    echo P::s(), "\n", Q::s(), "\n", (new P)->i(), "\n", (new Q)->i(), "\n", (new R)->t(), "\n";
}
