<?php
namespace N;
enum E: string { case A='a'; case B='b'; static function mk($x, $y) { return [$x, $y]; } function m($a, $b) { return [$this, $a, $b]; } const F = self::from(...); const G = strlen(?); }
var_dump(E::from(?)('a'), E::tryFrom(?)('z'), E::mk(?, 1)(2), E::A->m(?, 2)(1));
var_dump((E::F)('b'), (E::G)('xyz'));
echo (new \ReflectionFunction(E::from(?)))->getNumberOfParameters(), "\n";
trait T { function t($a, $b) { return [self::class, static::class, $a, $b]; } function mk() { return $this->t(?, 5); } static function st($q) { return static fn() => self::sx(?, $q); } static function sx(...$a) { return [static::class, $a]; } }
class C1 { use T; } class C2 extends C1 {}
var_dump((new C2)->mk()(1), C2::st(3)()(4));
#[\Attribute] class At { function __construct(public $c) {} }
#[At(trim(?, 'x'))] class U { public $p; }
var_dump(((new \ReflectionClass('N\U'))->getAttributes()[0]->newInstance()->c)('xax'));
