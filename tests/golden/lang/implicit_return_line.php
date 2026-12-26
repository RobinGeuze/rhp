<?php
// The return at the end of a body stands on the line of its closing brace.
class M {
  function nev(): never {
    $a = 1;
  }
  static function s(): never { }
  function t(): int {
     $a = 1;
  }
}
function f(): never {
  if (1) { echo "x\n"; }

}
$c = function(): never { };
$t = [fn() => (new M)->nev(), fn() => M::s(), fn() => (new M)->t(), "f"];
foreach ($t as $f) for ($i=0;$i<2;$i++) try { $f(); } catch (TypeError $e) { echo $e->getMessage(), " ", $e->getLine(), "\n"; }
try { $c(); } catch (TypeError $e) { echo $e->getLine(), "\n"; }
