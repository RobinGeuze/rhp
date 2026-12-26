<?php
// The same over the kinds of containers: with a handler that returns, then one
// that throws.
class T { public ?int $n = null; public int $i; public ?array $arr = null; public string $s='abc'; private $priv=1; public $u; public static $st; public static ?string $ts='xyz'; public O2|null $o=null;}
class O2 {}
class M { private $d=[]; function &__get($n){ echo "get $n\n"; if(!isset($this->d[$n])) $this->d[$n]=null; return $this->d[$n]; } function __set($n,$v){ echo "set $n ",json_encode($v),"\n"; $this->d[$n]=$v; } }
class S2 { public $a; function __set($n,$v){ echo "set $n\n"; $this->$n=$v; } }
#[AllowDynamicProperties] class A {}
function t($name, $f) { foreach([0,1] as $th) { set_error_handler(function($n,$m) use($th){ echo "  E: $m\n"; if($th) throw new Exception($m); });
 $o = new T; unset($o->u); $m=new M; $s=new S2; $a=new A; $str='abc'; $arr=['s'=>'abc','n'=>null,'f'=>false,5]; T::$st=null; T::$ts='xyz'; $r=null;
 echo "== $name $th\n";
 try { $r=$f($o,$m,$s,$a,$str,$arr); } catch (\Throwable $e) { do echo get_class($e),' ',$e->getMessage(),"\n"; while($e=$e->getPrevious()); }
 restore_error_handler();
 foreach ([$r,$o,$m,$s,$a,$str,$arr,T::$st,T::$ts] as $v) echo str_replace("\0", '~', serialize($v)), "\n"; } }
$i=0;
foreach ([
 function($o,$m,$s,$a,&$str,&$arr){ return $o->u++; },
 function($o,$m,$s,$a,&$str,&$arr){ return $o->u .= 'x'; },
 function($o,$m,$s,$a,&$str,&$arr){ return ++$o->i; },
 function($o,$m,$s,$a,&$str,&$arr){ return $o->i += 2; },
 function($o,$m,$s,$a,&$str,&$arr){ return $o->u += $zz; },
 function($o,$m,$s,$a,&$str,&$arr){ return $o->u %= 0; },
 function($o,$m,$s,$a,&$str,&$arr){ return $a->x .= 'q'; },
 function($o,$m,$s,$a,&$str,&$arr){ return $a->x['k'] .= 'q'; },
 function($o,$m,$s,$a,&$str,&$arr){ return $a->x->y .= 'q'; },
 function($o,$m,$s,$a,&$str,&$arr){ return $a->x['k']++; },
 function($o,$m,$s,$a,&$str,&$arr){ return $o->zz['k'] = 1; },
 function($o,$m,$s,$a,&$str,&$arr){ return $o->zz->x = 1; },
 function($o,$m,$s,$a,&$str,&$arr){ return $o->zz['k']['j'] =& $str; },
 function($o,$m,$s,$a,&$str,&$arr){ return $o->zz =& $str; },
 function($o,$m,$s,$a,&$str,&$arr){ $q=&$o->zz; $q=1; },
 function($o,$m,$s,$a,&$str,&$arr){ $q=&$o->zz['a']; $q=1; },
 function($o,$m,$s,$a,&$str,&$arr){ return $m->x[$u][$v] = 1; },
 function($o,$m,$s,$a,&$str,&$arr){ return $m->x .= $u; },
 function($o,$m,$s,$a,&$str,&$arr){ return $m->x[$u] .= 'q'; },
 function($o,$m,$s,$a,&$str,&$arr){ return $s->x .= 'q'; },
 function($o,$m,$s,$a,&$str,&$arr){ return $s->x[$u] = 'q'; },
 function($o,$m,$s,$a,&$str,&$arr){ return $s->x[$u][$v] = 'q'; },
 function($o,$m,$s,$a,&$str,&$arr){ return $o->s[1] = 'qq'; },
 function($o,$m,$s,$a,&$str,&$arr){ return $o->s['1'] = 5; },
 function($o,$m,$s,$a,&$str,&$arr){ return $o->s['1x'] = 'q'; },
 function($o,$m,$s,$a,&$str,&$arr){ return $o->s['x'] = 'q'; },
 function($o,$m,$s,$a,&$str,&$arr){ return $arr['s'][1.5] = [1]; },
 function($o,$m,$s,$a,&$str,&$arr){ return $arr['s'][$u] = $v; },
 function($o,$m,$s,$a,&$str,&$arr){ return $arr['s'][5] = ''; },
 function($o,$m,$s,$a,&$str,&$arr){ return $arr['s'][5.5] = 'kk'; },
 function($o,$m,$s,$a,&$str,&$arr){ return $arr['s'][$u][$v] = 'kk'; },
 function($o,$m,$s,$a,&$str,&$arr){ return $arr['f'][$u][$v] = 'kk'; },
 function($o,$m,$s,$a,&$str,&$arr){ return $arr['f'][$u][$v] .= 'kk'; },
 function($o,$m,$s,$a,&$str,&$arr){ return $arr[$u][] = $v; },
 function($o,$m,$s,$a,&$str,&$arr){ return $arr[][$u][$v] = $w; },
 function($o,$m,$s,$a,&$str,&$arr){ return $arr['n'][$u][$v] += 2; },
 function($o,$m,$s,$a,&$str,&$arr){ return $arr[5][$u][$v] += 2; },
 function($o,$m,$s,$a,&$str,&$arr){ return $o->n[$u][$v] = 2; },
 function($o,$m,$s,$a,&$str,&$arr){ return $o->arr[$u][$v] = 2; },
 function($o,$m,$s,$a,&$str,&$arr){ return $o->arr[$u][$v] += 2; },
 function($o,$m,$s,$a,&$str,&$arr){ return T::$st[$u][$v] = 2; },
 function($o,$m,$s,$a,&$str,&$arr){ return T::$st[$u][$v] .= 2; },
 function($o,$m,$s,$a,&$str,&$arr){ return T::$ts[1] = 'kk'; },
 function($o,$m,$s,$a,&$str,&$arr){ return T::$ts[$u] = 'k'; },
 function($o,$m,$s,$a,&$str,&$arr){ return $o->priv[$u][$v] = 'k'; },
 function($o,$m,$s,$a,&$str,&$arr){ $ao=new ArrayObject; $ao[$u][$v]=1; $ao[$u][$v][$w]++; return $ao->getArrayCopy(); },
 function($o,$m,$s,$a,&$str,&$arr){ unset($arr[$u][$v][$w]); unset($arr['s'][$v][$w]); },
 function($o,$m,$s,$a,&$str,&$arr){ unset($arr['f'][$v][$w]); },
 function($o,$m,$s,$a,&$str,&$arr){ unset($arr[0][$v][$w]); },
 function($o,$m,$s,$a,&$str,&$arr){ $x=&$arr[1.5][$v][$w]; },
 function($o,$m,$s,$a,&$str,&$arr){ return $str[1] = new class { function __toString(){ return 'QQ'; } }; },
 function($o,$m,$s,$a,&$str,&$arr){ return $str[1.2] = new class { function __toString(){ return 'QQ'; } }; },
] as $f) t($i++, $f);
