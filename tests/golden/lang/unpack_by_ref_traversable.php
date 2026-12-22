<?php
// Each by-reference argument unpacked from a Traversable warns as it is
// fetched, also when a later one throws.
set_error_handler(function ($n, $m) { echo $m, "\n"; return true; });
function g() { yield 1; echo "between\n"; yield 'b' => 2; throw new Exception('g'); }
function r(&$a, &$b = 0, ...$c) { var_dump($a, $b); }
function v(&...$a) { var_dump(count($a)); }
function it() { yield 1; echo "between\n"; yield 2; }
v(...it());
r(...it());
r(...[5], ...new ArrayIterator(['b' => 6]));
try { r(...g()); } catch (Exception $e) { echo $e->getMessage(), "\n"; }
