<?php
namespace Dep;
use Foo\Bar as let;
use Foo\is;
use Foo\_;
use function Foo\is as is2, Foo\let;
use function Foo\_;
use const Foo\is;
class A {
    const namespace = 1, is = 2;
    function __construct($a = 1) {
        if ($a) return;
        return $a;
    }
    function __destruct() { return; }
    function __debugInfo(): ?array { return []; }
}
class B {
    function __construct(
        $a,
        $b = 2
    ) { yield 1; }
    function __destruct() {
        return f(1,
            2);
    }
    function __debuginfo(): array|null { return null; }
}
trait C { function __construct() { return function () { return 1; }; } }
enum E { case namespace; case let; }
$c = new class extends A { function __debugInfo(): null|array { return []; } };
function is() {
    try {
        return 1;
    } finally {
        try { return 2; } finally { $f = function () { return 3; }; return $f; }
    }
}
function readonly(let $a, ?_ $b, is|int $c): _ {}
function takes(\let $a) {}
$f = fn(is $x): let => $x;
function g() { try { yield 1; } finally { return; } }
echo "loaded\n";
