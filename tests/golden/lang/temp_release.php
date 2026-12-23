<?php
// When a temporary operand of a condition, comparison, cast, switch or
// match is released, and what that does to object ids.
ob_start(fn($s) => str_replace(__DIR__ . '/', '', $s), 1);
class D{ public $n; function __construct($n){ $this->n=$n; } function __destruct(){ echo "d{$this->n} "; } static function mk($n){ return new D($n); } function i($n){ return new D($n); } }
function mk($n){ return new D($n); }
if(D::mk(13)) echo "in "; echo "|A\n";
if(mk(13)) echo "in "; echo "|B\n";
if(new D(13)) echo "in "; echo "|C\n";
$o=new D('o'); if($o->i(13)) echo "in "; echo "|D\n";
echo D::mk(19)==D::mk(20)?'eq':'ne'; echo "|E\n";
echo mk(19)==mk(20)?'eq':'ne'; echo "|F\n";
$q=(bool)D::mk(12); echo "|G\n"; $q=(bool)mk(12); echo "|H\n"; $q=!mk(12); echo "|I\n"; $q=mk(1)&&mk(2); echo "|J\n";
while(D::mk(14)){ echo "w "; break; } echo "|K\n"; switch(D::mk(15)){ default: echo "sw "; } echo "|L\n"; if(!D::mk(1)){}else echo "in "; echo "|M\n"; $q=D::mk(1)?2:3; echo "|N\n"; $q=D::mk(1)===D::mk(2); echo "|O\n"; $q=match(D::mk(1)){ default=>5 }; echo "|P\n"; D::mk(3)==null; echo "|Q\n"; $q=D::mk(1) instanceof D; echo "|R\n"; $q=is_object(D::mk(1)); echo "|S\n"; $q=D::mk(1)||0; echo "|T\n"; $q=D::mk(3)!=1; echo "|U\n";

class A { function m() {} function fcc() { return $this->m(...); } }
$a = new A;
var_dump($a->fcc() == $a->fcc(), $a->m(...) == (new A)->m(...), new A == new A);
for ($i = 0; $i < 8; $i++) $l[] = new A;
foreach ($l as $x) echo spl_object_id($x), ' ';
echo "\n";
