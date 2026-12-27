<?php

// `return $x;` of an undefined variable from a by-reference function: the
// check of the return type warns (again when a loop was freed), the return
// itself does not. `return $GLOBALS` is allowed there.
set_error_handler(function($n,$m,$f,$l){ echo "H $l: $m\n"; return true; });
function &a() { return $x; } echo "a\n"; $r=&a(); var_dump($r);
function &d(): ?int { return $x; } echo "d\n"; $r=&d(); var_dump($r);
function &d1(): ?int { if (1) { return $x; } } echo "d1\n"; $r=&d1(); 
function &d3(): ?int { $x=&$y; return $x; } echo "d3\n"; $r=&d3();
function &d4(): ?int { $x=&$y; unset($x); return $x; } echo "d4\n"; $r=&d4();
function &d5(): ?int { static $s; return $s; } echo "d5\n"; $r=&d5();
function &d6(): ?int { return $x['a']; } echo "d6\n"; $r=&d6();
function &d7(): ?int { try { return $x; } finally { echo "fin\n"; } } echo "d7\n"; $r=&d7();
function &d8(): ?int { foreach([1] as $q) { return $x; } } echo "d8\n"; $r=&d8();
function &d9(): mixed { return $x; } echo "d9\n"; $r=&d9();
function &da(): int { return $x; } echo "da\n"; try { $r=&da(); } catch (TypeError $e) { echo $e->getMessage(), "\n"; }
function &db(): null { return $x; } echo "db\n"; $r=&db();
function &dc(): ?int { return $$x; } echo "dc\n"; $r=&dc();
function &dd(): ?int { return $x ?? null; } echo "dd\n"; $r=&dd();
function &de(): ?array { return $_SESSION; } echo "de\n"; $r=&de();
function &df($c): ?int { if ($c) unset($c); return $c; } echo "df\n"; $r=&df(1);
echo "g\n"; $f=function&(): ?int { return $x; }; $r=&$f(); $f=fn&(): ?int => $x; $r=&$f();
set_error_handler(function($n,$m,$f,$l){ throw new Exception($m); });
try { $r=&d(); } catch (Exception $e) { echo $e->getLine(), "\n"; }
restore_error_handler(); $k=0; set_error_handler(function($n,$m,$f,$l) use (&$k) { if ($k++) throw new Exception($m); });
try { $r=&d(); echo "no\n"; } catch (Exception $e) { echo $e->getLine(), "\n"; }
restore_error_handler(); function &ga() { return $GLOBALS; } $r = &ga(); echo gettype($r), "\n";
$f = fn&(): int|array => $GLOBALS; $r = &$f(); echo gettype($r), "\n";
