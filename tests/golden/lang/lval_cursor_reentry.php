<?php
// Compound assignments whose operator runs PHP code that writes elements of
// its own: the outer write still lands where it was going.
class TS {
    function __construct(public $f = null) {}
    function __toString() { $l = []; $l[0] = 1; $l['x']['y'] = 2; $l['x']['y']++; $l[0] .= 'q'; if ($this->f) { ($this->f)(); } return "7"; }
}
class C { public static $s = 's'; public static $a = ['k' => 'z']; public $p = 'p'; public $q = ['k' => ['l' => 'z']]; }

$a = ['k' => 'z'];
$a['k'] .= new TS;
$a['new']['er'] = 'n';
$a['new']['er'] .= new TS;
var_dump($a);

$b = ['k' => 'z'];
$b['k'] .= new TS(function () { $GLOBALS['zz'][0] = 1; });
var_dump($b, $zz);

$o = new C;
$o->p .= new TS;
$o->q['k']['l'] .= new TS;
C::$s .= new TS;
C::$a['k'] .= new TS;
var_dump($o, C::$s, C::$a);

$n = 'v';
$$n = ['k' => 'z'];
$$n['k'] = 1;
${$n}['k'] .= new TS;
$GLOBALS['g'] = 'g';
$GLOBALS['g'] .= new TS;
var_dump($v, $g);

echo "-- an object that is its own property\n";
$t = new C;
$t->p = &$t;
try { unset($t->p[0]); } catch (Error $e) { echo $e->getMessage(), "\n"; }
unset($t->p->p->q['k']['l']);
var_dump($t->q);
unset($t->p->p);
var_dump($t);
