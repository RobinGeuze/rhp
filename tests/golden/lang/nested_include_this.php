<?php
// $this in a file that a file without $this includes, in eval() and in variables.
class A { public $n = 1;
 function m() { include __DIR__.'/nested_include_this/outer.inc'; }
 function c() { $f = function() { include __DIR__.'/nested_include_this/outer.inc'; }; $f(); $f = fn() => include __DIR__.'/nested_include_this/outer.inc'; $f(); }
 function e() { eval('include __DIR__."/nested_include_this/outer.inc";'); eval('eval(\'echo $this->n, "\n";\');'); }
 function d() { $n='this'; eval('$n="this"; echo $$n->n, "\n";'); eval('extract(["q"=>1]); var_dump(compact("this")["this"] === $this);'); }
 function g() { eval('$f = function () { return eval(\'return isset($this) ? $this->n : "none";\'); }; echo $f(), "\n"; $z = static function () { return eval(\'return isset($this) ? $this->n : "none";\'); }; echo $z(), "\n";'); }
 function gen() { eval('$f = (function () { yield 1; include __DIR__."/nested_include_this/outer.inc"; }); foreach ($f() as $_);'); }
 function dv() { eval('var_dump(array_keys(get_defined_vars()));'); $c = (function() { eval('var_dump(array_keys(get_defined_vars()));'); }); $c(); }
 static function s() { try { include __DIR__.'/nested_include_this/outer.inc'; } catch (Error $e) { echo $e->getMessage(), "\n"; } }
}
$a = new A; foreach (['m','c','e','d','g','gen','dv','s'] as $m) { echo "== $m\n"; $a->$m(); }
eval('echo isset($this) ? 1 : 0, "\n";');
