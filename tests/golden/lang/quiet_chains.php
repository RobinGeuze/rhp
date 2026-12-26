<?php
// isset(), empty() and ?? over chains: a nullsafe guard leaves the whole chain
// (nothing after it runs), a receiver goes once it is read, an operand is not
// kept, and only ?? reads an undefined name aloud.
class D { public $n; public $o; public $a=['k'=>1]; static $s; static $arr; function __construct($n){$this->n=$n;} function __destruct(){echo "~$this->n\n";} function me(){echo "me\n"; return $this;} function nul(){return null;} }
function f($x='f'){ echo "$x()\n"; return 'k'; }
function mk($n){ $d=new D($n); $d->o=new D($n.'o'); return $d; }
set_error_handler(function($n,$m){ echo "W $m\n"; return true; });
function t(){
  $n=null; $o=mk('v');
  echo "1\n"; var_dump(isset($n?->a[f()]));
  echo "2\n"; var_dump(isset($n?->a[f()]->b[f()]));
  echo "3\n"; var_dump($n?->a[f()] ?? 'd');
  echo "4\n"; var_dump(empty($n?->a[f()]));
  echo "5\n"; var_dump(isset($n?->{f()}));
  echo "6\n"; var_dump(isset($u?->{f()}->x));
  echo "7\n"; var_dump(isset($u?->me()->z[f()]));
  echo "8\n"; var_dump($u?->me()->z[f()] ?? 'd');
  echo "9\n"; var_dump(isset($u?->me()->me()->z));
  echo "10\n"; var_dump(isset($u?->me()?->z));
  echo "11\n"; var_dump(empty($u?->me()->z));
  echo "12\n"; var_dump(isset(($n?->a)[f()]));
  echo "13\n"; var_dump(isset($o?->a[f()]), $o?->a[f()] ?? 'd', empty($o?->a[f()]));
  echo "14\n"; var_dump(isset($o->nul()?->a[f()]));
  echo "15\n"; var_dump(isset(mk('x')?->o->n) ? 'yes':'no');
  echo "16\n"; var_dump(mk('y')?->o->n ?? 'no');
  echo "17\n"; var_dump(empty(mk('z')?->o->n));
  echo "18\n"; echo isset(mk('q')?->o->n[0]) ? "in\n":"no\n";
  echo "19\n"; for ($i=0; isset(mk("l$i")->me()?->o->n) && $i<2; $i++) echo "in\n";
  echo "20\n"; if (isset($o?->o->n, $n?->a[f()], $o->{f('never')})) echo "in\n"; else echo "el\n";
  echo "21\n"; if (!isset($n?->a[f()])) echo "in\n";
  echo "22\n"; if (empty($n?->a[f()])) echo "in\n";
  echo "23\n"; $n?->a[f()] ?? print("dd\n");
  echo "24\n"; var_dump(isset($n?->a::$s), isset($o?->me()::$s));
  echo "25\n"; var_dump(isset($$u), isset($$n), isset($GLOBALS[$u]), empty($GLOBALS[$u]), empty($$u));
  echo "26\n"; var_dump($$u ?? 1, $GLOBALS[$u] ?? 1);
  echo "27\n"; var_dump(isset($GLOBALS[$u]['x']), isset($GLOBALS[$u]->x), empty($GLOBALS[$u]['x']));
  echo "28\n"; var_dump(isset($a[$n?->x[f()]]));
  echo "29\n"; var_dump(isset($n?->a?->b[f()]->c?->d));
  echo "30\n"; var_dump(isset($o?->o?->n), $o?->o?->zz?->yy[f()] ?? 'd');
  echo "31\n"; $r = "x{$n?->a}y"; var_dump($r);
  echo "32\n"; var_dump(isset(D::$arr[$u]), isset($o->{$u}), isset($o?->{$u}), empty($o->{$u}));
  $n=['a'=>1];
  echo "33\n"; var_dump(isset($n?->a), $n?->a ?? 3, empty($n?->a), isset($n?->a->b));
  $e='E'; $GLOBALS['gg']=0; $gg='gg'; $zero=0; $zn='zero';
  echo "34\n"; var_dump(empty($GLOBALS[$gg]),isset($GLOBALS[$gg]),empty($$zn),isset($$zn), isset(${'this'}), empty(${'this'}));
  D::$s=new D('S');
  echo "35\n"; var_dump(isset(D::$s) && (function(){D::$s=null; echo "in\n"; return 1;})());
  D::$s=new D('S');
  echo "36\n"; for(;isset(D::$s);){ D::$s=null; echo "in\n";}
  D::$s=new D('S'); $nm='s';
  echo "37\n"; for(;isset(D::$$nm);){ D::$s=null; echo "in\n";}
  $dd=new D('S'); $nm='dd';
  echo "38\n"; for(;isset($$nm);){ $dd=null; echo "in\n";}
  $dd=new D('S'); $nm='dd';
  echo "39\n"; echo empty($$nm) ? 1 : "no".($dd=null)."\n";
  D::$s=new D('S');
  echo "40\n"; echo match(true){ isset(D::$s) => (function(){D::$s=null; echo "in\n"; return 1;})(), default=>2}, "\n";
  D::$s=new D('S'); 
  echo "41\n"; var_dump(empty(D::$s) || (function(){D::$s=null; echo "in\n"; return 1;})());
  echo "42\n"; var_dump(isset(D::$nope), empty(D::$nope), D::$nope ?? 1);
  echo "43\n"; try { var_dump(isset(No::$nope)); } catch (Error $e) { echo $e->getMessage(),"\n"; }
}
t();
class G { public $n; function __construct($n){$this->n=$n;} function __destruct(){echo "~$this->n\n";} function __isset($k){echo "isset $k\n"; return true;} function __get($k){ echo "get $k\n"; return new D('g'.$k);} function me(){return $this;} }
class A implements ArrayAccess { public $n; function __construct($n){$this->n=$n;} function __destruct(){echo "~$this->n\n";} function offsetExists($k):bool{echo "ex\n"; return true;} function offsetGet($k):mixed{echo "og\n"; return new D('d');} function offsetSet($k,$v):void{} function offsetUnset($k):void{} }
function u(){
 $i=0;
 while (empty((new G('G'))->me()->o)) { echo "x\n"; break; }
 echo "b\n"; do { echo "l\n"; if ($i++>2) break; } while (empty((new A('A'))['o']));
 echo "c\n"; var_dump(isset((new G('G'))->me()->o->n), (new G('G'))->o->n ?? 1);
 echo "d\n"; var_dump(isset((new G('G'))->me()?->o->n));
 echo "e\n"; var_dump(empty((new G('G'))->me()?->o->n));
 echo "f\n"; $g=new G('G'); var_dump(empty($g->o), empty($g?->o), isset($g?->o->a['k']));
 echo "g\n"; $a=new A('A'); var_dump(empty($a['x']), isset($a['x']->n), $a['x']->n ?? 1);
}
u();
