<?php
// unset() below a property that was unset makes it null; foreach by reference goes
// on over what its reference holds, wherever the variable points.
set_error_handler(function($n,$m){ echo "[$m]\n"; return true; });
class M{ public $p; public $q=1; function t(){ foreach($this as &$v) $v=5; var_dump($this); } } class T { public int $p=1; public ?array $n; }
$m=new M; unset($m->p); unset($m->p[1]); var_dump($m); $m=new M; unset($m->z[1][2]); var_dump($m); $m=new M; unset($m->z->y); var_dump($m); $m=new M; unset($m->z->y[1]); var_dump($m); $k='w'; unset($m->$k[1]); var_dump($m);
$t=new T; try{ unset($t->n[1]); }catch(Error $e){ echo $e->getMessage(),"\n"; } var_dump($t); $s=new stdClass; unset($s->a[1]); var_dump($s);
class G{ function __get($n){ echo "get $n\n"; return [1]; } } $g=new G; unset($g->a[0]); var_dump($g); readonly class R{ public array $a; function __construct(){ try{ unset($this->a[1]); }catch(Error $e){ echo $e->getMessage(),"\n"; } } } var_dump(new R);
function f($n){ $q=0; $e=[1,2,3]; foreach($e as &$c){ if(++$q>6) break; echo is_object($c)?"o":json_encode($c); if($n==0) $e=null; if($n==1) unset($e); if($n==2){ $z=null; $e=&$z; } if($n==3){ $c=9; $e=5; } if($n==4){ $e=null; break; } if($n==5){ if(!is_array($c)) $e=[[7]]; if (++$q>4) break; } if($n==6){ $z=[4,5,6]; $e=&$z; } if($n==7) { $e=new M; } if($n==8){ $z=new M; $e=&$z; } if($n==9){ unset($e); $e=null; } } echo "|$n\n"; }
for($i=0;$i<10;$i++) f($i);
$m=new M; unset($m->p); try{ $m->p->x=1; }catch(Error $e){ echo $e->getMessage(),"\n"; } var_dump($m); $m=new M; unset($m->p); unset($m->p->x); var_dump($m); $m=new M; unset($m->p); unset($m->p->x[1]); var_dump($m);
class G2{ public $p; function __get($n){ echo "get $n\n"; return [1]; } } $g=new G2; unset($g->p); unset($g->p[0]); var_dump($g);
function h($n){ $q=0; $e=[1,2,3]; foreach($e as &$c){ if(++$q>6) break; echo is_object($c)?"o":json_encode($c); if($n<3){ $e=new M; } if($n==1) unset($e); if($n==2){ $z=[4]; $e=&$z; } if($n==3){ $e=7; unset($e); } if($n==4){ $e='s'; $z=[1]; $e=&$z; } } echo "|$n\n"; } for($i=0;$i<5;$i++) h($i);
function hh(){ $q=0; $o=new M; foreach($o as $k=>&$v){ if(++$q>6) break; echo $k; $o=new M; unset($o); } echo "\n"; $o=new M; $p=$o; foreach($o as $k=>&$v){ echo $k; $v=[$k]; $o=null; } echo "\n"; var_dump($o,$p); $o=new M; foreach($o as $k=>&$v){ echo $k; unset($o); } var_dump(isset($o)); $o=new M; foreach($o as &$v){} var_dump([$o]); foreach($o as &$o){ echo gettype($o); } echo "\n"; } hh();
(new M)->t(); $go=new M; foreach($go as $k=>&$v){ echo $k; $GLOBALS['go']=5; } echo "\n"; foreach(new M as &$v){ echo json_encode($v); }
