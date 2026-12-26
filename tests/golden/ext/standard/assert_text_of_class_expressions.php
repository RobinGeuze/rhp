<?php
// assert()'s text keeps the parentheses that make a name a constant.
class Foo
{
    const C = 1;
    public static $p = 1;
    public static function m() { return 1; }
}
const bar = 'Foo';
const baz = new stdClass();
ini_set('zend.assertions', 1);
$f = new Foo();
$n = 'Foo';
foreach ([
    fn() => assert(!$f instanceof (bar)), fn() => assert(!$f instanceof Foo), fn() => assert(!$f instanceof $n),
    fn() => assert(!new (bar)()), fn() => assert(!new ($n)()), fn() => assert(!(bar)::C), fn() => assert(!($n)::C),
    fn() => assert(!(bar)::m()), fn() => assert(!(bar)::$p), fn() => assert((baz)::class === ''),
    fn() => assert(!('Foo')::C), fn() => assert(!Foo::C),
] as $a) {
    try {
        $a();
    } catch (AssertionError $e) {
        echo $e->getMessage(), "\n";
    }
}
