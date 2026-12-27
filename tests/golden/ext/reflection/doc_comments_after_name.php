<?php
// Doc comments the parser claims with the token after a name or default.
class A {
    /** a */ public $a /** a2 */;
    public $b = 1 /** b */, $c /** c */ = 2, $d;
    /** X */ const X = 1 /** X2 */, Y = 2;
    function __construct(
        /** p */ private int $p,
        protected $q = [1, 2] /** q */,
        /** lost */ public $r /** r */ = 5,
        $s = 1,
    ) {}
    public $h { set(/** v */ $v) { } get => 1; }
}
/** f */
function f(/** one */ #[SensitiveParameter] ?int &...$one) {}
foreach (['a', 'b', 'c', 'd', 'p', 'q', 'r'] as $n) { var_dump((new ReflectionProperty('A', $n))->getDocComment()); }
foreach (['X', 'Y'] as $n) { var_dump((new ReflectionClassConstant('A', $n))->getDocComment()); }
foreach ((new ReflectionMethod('A', '__construct'))->getParameters() as $p) { var_dump($p->getDocComment()); }
var_dump((new ReflectionProperty('A', 'h'))->getHook(PropertyHookType::Set)->getParameters()[0]->getDocComment());
var_dump((new ReflectionFunction('f'))->getDocComment(), (new ReflectionParameter('f', 0))->getDocComment(), (new ReflectionParameter('strlen', 0))->getDocComment());
var_dump(false && new A(?), false && A::nope?->x(...));
