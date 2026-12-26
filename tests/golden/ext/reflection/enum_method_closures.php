<?php

// Closures of an enum's built-in methods, and the prototype of a method's
// closure.
enum S: string { case A = 'a'; }
enum U { case X; }
interface I { function m(int $a); }
class C implements I { function m(int $a) {} static function s() {} function real() { return function () {}; } }
foreach ([S::A->from(...), S::tryFrom(...), Closure::fromCallable([S::A, 'cases']), Closure::fromCallable('U::cases'),
    DateTime::createFromFormat(...), (new ArrayObject)->count(...), (new C)->m(...), C::s(...), strlen(...)] as $c) {
    var_dump($c);
    $r = new ReflectionFunction($c);
    echo preg_replace('/@@.*/', '@@', (string) $r);
    var_dump($r->getClosureScopeClass()?->name, $r->getClosureCalledClass()?->name, $r->isStatic());
}
echo strtok((string) new ReflectionFunction((new C)->real()), "\n"), "\n";
