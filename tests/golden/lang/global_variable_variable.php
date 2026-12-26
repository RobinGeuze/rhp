<?php

// `global $$n` reads the name twice: two warnings, and $this is refused.
set_error_handler(function ($n, $m, $f, $l) { echo "[$l: $m]\n"; return true; });
function f(){ global $$a; echo "1\n"; $n='g1'; global $$n; $g1=5; global ${'g'.$u}; global ${$b}; $n=[1]; global $$n; }
f(); var_dump($g1);
echo "top\n";
global $$q;
$n='z'; global $$n; var_dump($z); global ${'a'.'b'};
echo "end\n";
$k='this'; try { global $$k; } catch (Error $e) { echo $e->getMessage(), "\n"; }
class A { function m() { $k='this'; try { global $$k; } catch (Error $e) { echo $e->getMessage(), "\n"; } $k='_GET'; global $$k; var_dump($k); } } (new A)->m();
