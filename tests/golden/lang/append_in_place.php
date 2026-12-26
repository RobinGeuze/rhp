<?php
// `.=` extends a string only its place holds; every other holder keeps the old
// one. (The loops take minutes when each append copies.)
set_error_handler(function ($n, $m) { echo "E: $m\n"; });
class P { public $s='a'; public ?string $t='b'; public int|string $u='c'; public static $st='d'; public readonly string $ro; private(set) string $ps='e'; public string $h='f' { set { echo "set $value\n"; $this->h=$value; } } public $n=5; public $arr=['k'=>'v'];
 function __construct(){ $this->ro='r'; } }
$o=new P; $q=clone $o;
var_dump($o->s .= 'x', $o->s .= 1, $o->s .= 1.5, $o->s .= true, $o->s .= false, $o->s .= null, $o->s .= $o->s, $o);
$keep=$o->s; $o->s .= 'Z'; var_dump($keep, $o->s); $r = $o->s .= 'Y'; $o->s .= 'W'; var_dump($r,$o->s);
$o->t .= 5; $o->u .= 5; P::$st .= 5; P::$st .= P::$st; $o->n .= 5; $o->h .= 5; var_dump($o, P::$st, $q);
try { $o->ps .= 1; } catch (Error $e) { echo $e->getMessage(),"\n"; } try { $o->ro .= 1; } catch (Error $e) { echo $e->getMessage(),"\n"; }
$a=['k'=>'v',['w'],'n'=>1.5]; $b=$a; $a['k'].='1'; $a[0][0].=2; $a['n'].='x'; $x=&$a['k']; $a['k'].='r'; $x.='s'; $c=$a; $a['k'].='t'; var_dump($a,$b,$c);
foreach ($a as $k=>&$v) { $a['n'].='q'; if (is_string($v)) $v.=$k; } unset($v); var_dump($a);
$a=['k'=>'v']; $a['k'].=$a['k']; $a['k'].=$a['k'].$a['k']; var_dump($a); $a['k'].=$a; $a['k'].=new class { function __toString() { global $a; $a['k']='gone'; return 'O'; } }; var_dump($a);
$o->arr['k'].='1'; $o->arr['k'].=2; $o->arr['z'].='u'; $o->arr['k'].=$undef; var_dump($o->arr, $q->arr);
function &g(){ static $s=['']; return $s; } $g=&g(); $g[0].='a'; $g[0].=1; var_dump(g());
$s='x'; $s.=NAN; $s.=INF; $s.=-0.0; $s.=1e100; $t=$s; $s.=1; var_dump($s,$t); $f=fn()=>1; try { $s.=$f; } catch (Error $e) { echo $e->getMessage(),"\n"; }
$i=1; $z='a'.$i.$i.'b'.true.null. 2.5; $y=$i.'a'.$i; var_dump($z,$y); $name='dyn'; $$name='1'; $$name.=2; var_dump($dyn); $GLOBALS['dyn'].=3; var_dump($dyn);
$str='abc'; try { $str[1].='x'; } catch (Error $e) { echo $e->getMessage(),"\n"; }
$s = ''; $w = ['k' => ['']]; $o = new P;
for ($i = 0; $i < 400000; $i++) { $s .= $i; $w['k'][0] .= 'ab'; $o->s .= $i; $o->t .= 1.5; P::$st .= true; }
var_dump(strlen($s), strlen($w['k'][0]), strlen($o->s), strlen($o->t), strlen(P::$st));
