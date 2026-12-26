<?php
// An error of a promoted parameter has the line of the parameter.
ob_start(fn($b) => str_replace(__DIR__ . '/', '', $b));
class P { public function __construct(
  public int $a,
  private readonly array $b,
  public string $h { set { throw new Exception("h"); } }
 ) {} }
try { new P(1, [], 'x'); } catch (Exception $e) { echo $e->getLine(), "\n", $e->getTraceAsString(), "\n"; }
class Q { public int $x { set { throw new Exception("q"); } } 
function __construct(int $z) {} }
class R extends Q { public function __construct(
   public
   int $x) {} }
try { new R(1); } catch (Exception $e) { echo $e->getLine(), "\n", $e->getTraceAsString(), "\n"; }
$r = new ReflectionClass('P'); $o = new P2(1);
class P2 { function __construct(
 public readonly int $a) { } }
try { $o->__construct(2); } catch (Error $e) { echo $e->getMessage(), $e->getLine(), "\n", $e->getTraceAsString(), "\n"; }
