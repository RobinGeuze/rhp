<?php
class L { public $a=1; public $b; function __isset($n){ echo "isset($n) "; global $rc; if ($n=='a') { $this->a = 3; } if ($n=='mk') { $rc->resetAsLazyGhost($this, function($o){ echo "reinit "; $o->a='fresh'; unset($o->b);}); } return true; } function __get($n){ echo "get($n) "; return 'G'.$n; } }
$rc=new ReflectionClass('L');
$mk=fn()=>$rc->newLazyGhost(function($o){ echo "init "; unset($o->a,$o->b); });
$o=$mk(); var_dump($o->a ?? 'd'); var_dump($o);
$o=$mk(); var_dump(empty($o->a)); $o=$mk(); var_dump(isset($o->a)); $o=$mk(); var_dump($o->b ?? 'd');
$o=new L; var_dump($o->mk ?? 'd'); var_dump($o->a ?? 'd', $o->b ?? 'd');
$mp=fn()=>$rc->newLazyProxy(function($o){ echo "initp "; $r=new L; unset($r->a,$r->b); return $r; });
$o=$mp(); var_dump($o->a ?? 'd'); var_dump($o); $o=$mp(); var_dump(empty($o->a)); var_dump($o->b ?? 'd'); var_dump($o->zz ?? 'd');
$o=$mk(); var_dump($o->a['x'] ?? 'd'); $o=$mp(); var_dump($o->a->q ?? 'd');
class Sub extends L { function __isset($n){ parent::__isset($n); $r=$this->$n ?? 'inner'; echo "inner=",json_encode($r)," "; return true; } }
$s=new Sub; unset($s->a,$s->b); var_dump($s->a ?? 'd', $s->b ?? 'd', $s->zz ?? 'd', empty($s->zz));
class Priv { private $x=1; function __isset($n){ $this->x=2; return true; } function __get($n){ return 'got'; } } var_dump((new Priv)->x ?? 'd', empty((new Priv)->x)); class Pc extends Priv { function t(){ return $this->x ?? 'd'; } } var_dump((new Pc)->t());
