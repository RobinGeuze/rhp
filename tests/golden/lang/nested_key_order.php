<?php
// php fetches a path step by step: what one key has to say comes before the
// next undefined variable is read, and nothing after a refused container is.
set_error_handler(function($n,$m){ echo "  E: $m\n"; });
function r($n,$f){ echo "== $n\n"; try { $f(); } catch (\Throwable $e) { echo get_class($e),': ',$e->getMessage(),"\n"; } }
r('1', function(){ $a=[]; $a[$u][$v]=$w; var_dump($a); });
r('2', function(){ $a=[]; $a[1.5][2.5]=$w; var_dump($a); });
r('3', function(){ $a=[]; $a[$u][1.5][$v] .= $w; var_dump($a); });
r('4', function(){ $a=[[]]; $x = $a[$u][$v][1.5]; });
r('5', function(){ $a=[]; $a[$u][$v]++; var_dump($a); });
r('6', function(){ $a=[]; unset($a[$u][$v]); $a=[''=>[]]; unset($a[$u][$v]); });
r('7', function(){ $a=[]; $a[$u][]=&$b[$v][$w]; var_dump($a,$b); });
r('8', function(){ $a=[]; var_dump(isset($a[$u][$v]), $a[$u][$v] ?? 1); });
r('9', function(){ $o=new stdClass; @$o->x[$u][$v]=1; $o->x[$u][1.5]=1; var_dump($o);});
r('10', function(){ $a=[]; [$a[$u][$v], $a[1.5][$w]] = [1,2]; var_dump($a); });
r('11', function(){ $a=[]; $a[null][true][1.5]=1; var_dump($a); });
r('12', function(){ $a='abc'; $x=$a[$u][1.5]; });
r('13', function(){ $a=[]; $a[$u][$v] ??= $w; var_dump($a); });
r('14', function(){ $a=[]; $a[[]][$v] = $w; });
r('15', function(){ $a=[]; $a[$v][[]] = $w; });
r('16', function(){ $a=[]; $a[$u][new stdClass][$v] = $w; });
r('17', function(){ $a=[]; foreach([1] as $a[$u][$v]); var_dump($a); });
r('18', function(){ $a=[]; $a[$u][$v]=&$z; var_dump($a); });
r('19', function(){ $a=[]; $a[$i][$j][$k] = $i2; });
r('20', function(){ $a=5; $a[$u][$v]=1; });
r('21', function(){ $a=[]; $a[$u][$v]->p = $w; });
r('22', function(){ $a=[]; $a[$u][$v]->p[$w] = $z; });
r('23', function(){ $o=new stdClass; $o->{$u}[$v] = $w; var_dump($o);});
r('24', function(){ $o=new stdClass; $o->$u->$v = $w; });
class M { private $d=[]; function &__get($n){ echo "get $n\n"; if(!isset($this->d[$n])) $this->d[$n]=null; return $this->d[$n]; } }
class N { private $d=[]; function __get($n){ echo "get $n\n"; return ['a'=>1]; } }
class AA implements ArrayAccess { public $d=[]; function offsetGet($k):mixed { echo "oget "; var_dump($k); return $this->d[$k]??null; } function offsetSet($k,$v):void{ echo "oset"; var_dump($k,$v); $this->d[$k]=$v;} function offsetExists($k):bool{echo "oex\n"; return true;} function offsetUnset($k):void{echo "ounset\n";} }
r('100', function(){ $m=new M; $m->x['a'] .= 'q'; $m->x['b']['c']=1; var_dump($m); });
r('101', function(){ $m=new M; $m->x['a'] .= 'q'; $m->x['a']['b']=1; });
r('102', function(){ $m=new M; $m->x['a']++; $m->x[$u][$v]++; $m->x[$u][$v][$w] = 1; unset($m->x[$u][$v][$w]); var_dump($m); });
r('103', function(){ $n=new N; $n->x['a']++; $n->x['a'] .= 1; $n->x[$u]=1; $n->x[$u][$v]=1; $n->x[$u][$v].=$w; var_dump($n); });
r('104', function(){ $m=new M; $m->x .= $u; $m->y++; $m->z =& $u; var_dump($m); });
r('105', function(){ $a=new AA; $a[$u]=1; $a[$u][$v]=1; });
r('106', function(){ $a=new AA; $a[$u][$v]=1; $a[$u][$v]++; $a[$u][$v][$w] .= 1; unset($a[$u][$v]); var_dump($a); });
r('107', function(){ $a=new AA; $a[$u]++; $a[$u].=$w; $x=&$a[$u][$v]; var_dump($a); });
r('108', function(){ $a=new AA; $a[$u]=new AA; $a[$u][$v][$w]=1; $a[$u][$v]=$w; $a[$u][$v].=$w; var_dump($a); });
r('109', function(){ $a=new ArrayObject; $a[$u][$v]=1; $a[$u][$v]++; $a[1.5][$v][$w].='x'; $a[][$u]=1; unset($a[$u][$v]); var_dump($a); });
