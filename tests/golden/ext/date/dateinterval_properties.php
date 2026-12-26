<?php
// date_interval_write_property and its neighbours: a write converts at once,
// a reference works on a copy, and the property table is made late.
set_error_handler(function ($n, $m, $f, $l) { echo "$n: $m @$l\n"; return true; });
function t($n,$f){ echo "-- $n\n"; try { $r=$f(); if ($r!==null) var_dump($r); } catch (Throwable $e) { echo get_class($e),': ',$e->getMessage(),"\n"; } }
class G extends DateInterval { public $h='decl'; public function __get($n){ echo "get $n\n"; return 1; } public function __set($n,$v){ echo "set $n\n"; } public function __isset($n){ echo "isset $n\n"; return true; } public function __unset($n){ echo "unset $n\n"; } }
foreach (['DateInterval','G'] as $c) { echo "==== $c\n";
$n=fn()=>new $c('P1Y2M3DT4H5M6S');
t('conv',function() use($n){ $i=$n(); $i->y='7'; $i->m=1.9; $i->d=true; $i->h='12abc'; $i->i=null; $i->s=[1]; $i->f='0.25'; $i->invert='3'; return $i; });
t('days',function() use($n){ $i=$n(); $i->days=5; var_dump($i->days); return $i; });
t('ret',function() use($n){ $i=$n(); var_dump($i->h='9', $i->y=2.5, $i->f='0.1234567'); return $i->f; });
t('op',function() use($n){ $i=$n(); var_dump($i->h+=1.7, $i->i++, ++$i->i, $i->s--, $i->m.='1', $i->f+=0.5); $i->y??=9; $i->d**=2; return $i; });
t('ref',function() use($n){ $i=$n(); $r=&$i->h; $r=99; var_dump($i->h); return $i; });
t('refset',function() use($n){ $i=$n(); $z=44; $i->h=&$z; var_dump($i->h); $z=45; var_dump($i->h); });
t('byref',function() use($n){ $i=$n(); $f=function(&$x){ $x=77; }; $f($i->h); return $i->h; });
t('dim',function() use($n){ $i=$n(); $i->h[]=5; return $i->h; });
t('dim2',function() use($n){ $i=$n(); $i->h['a']['b']=5; return $i->h; });
t('unset',function() use($n){ $i=$n(); unset($i->h); var_dump($i->h, isset($i->h)); return $i; });
t('isset',function() use($n){ $i=$n(); $i->h=0; var_dump(isset($i->h), empty($i->h), isset($i->days), empty($i->days), property_exists($i,'h'), isset($i->nope), $i->h ?? 'x', isset($i->from_string)); });
t('dyn',function() use($n){ $i=$n(); $i->foo=1; $i->from_string='x'; return $i; });
t('foreachref',function() use($n){ $i=$n(); foreach($i as $k=>&$v) { if ($k==='h') $v=88; } unset($v); return $i->h; });
t('foreach',function() use($n){ $i=$n(); foreach($i as $k=>$v) { echo "$k=>",var_export($v,true)," "; } echo "\n"; });
t('clone',function() use($n){ $i=$n(); $i->h='8.9'; $j=clone $i; $j->h=3; var_dump($i->h,$j->h); return $j; });
t('ser',function() use($n){ $i=$n(); $i->h='8.9'; $i->x='q'; echo $s=serialize($i),"\n"; $u=unserialize($s); $u->h='2x'; return $u; });
t('exp',function() use($n){ $i=$n(); $i->h='8.9'; var_export($i); echo json_encode($i),"\n"; print_r((array)$i); print_r(get_object_vars($i)); });
t('list',function() use($n){ $i=$n(); [$i->h,$i->d]=['5.5',6.6]; return $i->h+$i->d; });
t('fstr',function(){ $i=DateInterval::createFromDateString('3 days'); $i->h='4.4'; var_dump($i->h,$i->d,isset($i->h)); var_dump($i); echo serialize($i),"\n"; $i->from_string=false; var_dump($i->from_string); return $i; });
t('refl',function() use($n){ $i=$n(); try { $p=new ReflectionProperty($i,'h'); $p->setValue($i,'5.5'); var_dump($p->getValue($i)); } catch (Throwable $e) { echo $e->getMessage(),"\n"; } return $i->h; });
t('big',function() use($n){ $i=$n(); $i->h=1e30; $i->f=1e30; $i->invert=5000000000; $i->y=new stdClass; $i->s=NAN; return $i; });
t('uninit',function() use($c){ $i=(new ReflectionClass($c))->newInstanceWithoutConstructor(); $i->h='5'; var_dump($i->h,isset($i->y)); return $i; });
t('extract',function() use($n){ $i=$n(); foreach([1,2] as $i->h){} foreach([['3.5']] as [$i->d]){} return [$i->h,$i->d]; });
t('add',function() use($n){ $i=$n(); $i->h='5.5'; $i->y=0; return (new DateTime('2020-01-01 UTC'))->add($i)->format('c').$i->format('%h %d %f'); });
t('settype',function() use($n){ $i=$n(); settype($i->h,'string'); return $i->h; });
t('clonewith',function() use($n){ $i=$n(); $j=clone($i,['h'=>'5.7']); return $j->h; });
}
