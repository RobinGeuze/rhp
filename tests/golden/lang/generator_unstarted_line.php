<?php
// A generator that has not started stands at its last parameter, a
// constructor's at the last promoted one.
function g($z = 1,
  $a = 1,
  $b = 2
  )

{
  yield $a;
}
function g2()

{

  yield 1;
}
function g3($z = 1,
  $b = PHP_INT_SIZE
    + 3,
  $c = [1,
   2]
  )

{
  yield $a;
}
$c = function ($z = 1,
  $a = 1,
  $b = 2
  ) use ($argc,
   $argv)
{
  yield $a;
};
$d = fn($z = 1,
  $a = 1,
  $b = 2
  ) =>
  yield $a;
class Foo {}
class P { #[Attr]
 public
  static
  function m(
  $a,
   string
    $b = 'x'
  ) { yield 1; }
  public
  function __construct(
   private
    int
     $x
   ,
   ?string
    $z = null
  ) { yield 1; } }
function g4($a = new Foo,
  $b = 1
  ) { yield 1; }
foreach ([g(), g2(), g3(), $c(), $d(), P::m(1), (new P(1))->__construct(1), g4()] as $g) { $r = new ReflectionGenerator($g); echo $r->getExecutingLine(), ' ', $r->getFunction()->getStartLine(), "\n"; }
