<?php
// Dumps and serialized forms keep a reference only while something else holds it.
set_error_handler(function ($n, $m) { echo "[$n $m]\n"; return true; });
// ArrayObject dumps
$a=[1,2,'k'=>3]; $r=&$a[0]; unset($r); $q=&$a[1]; $o=new ArrayObject($a); var_dump($o); print_r($o); var_export($o); echo "\n"; $it=new ArrayIterator($a); var_dump($it); debug_zval_refcount: var_dump((array)$o);
class AO extends ArrayObject { public $p=1; private $z=[1]; } $x=new AO(['a'=>1]); $v=5; $x->p=&$v; var_dump($x); $w=5; $x->dyn=&$w; unset($w); var_dump($x); var_dump($x->__serialize()); $u=unserialize(serialize($x)); var_dump($u);
$obj=new stdClass; $obj->a=1; $rr=&$obj->a; unset($rr); $oo=new ArrayObject($obj); var_dump($oo); $rr=&$obj->a; var_dump($oo);
$s=new SplObjectStorage; $s[new stdClass]=1; $s->d=1; $zz=&$s->d; var_dump($s); $y=clone $s; $zz=9; var_dump($y->d);
$l=new SplDoublyLinkedList; $l->push(1); $l->dyn=1; $t=&$l->dyn; $s2=$l->__serialize(); $t=7; var_dump($s2);
$h=hash_init('md5'); hash_final($h); try { clone $h; } catch (Throwable $e) { echo get_class($e),$e->getMessage(),"\n"; }
$h=hash_init('md5'); hash_update($h,'a'); $g=clone $h; hash_update($h,'b'); var_dump(hash_final($g)===md5('a'), hash_final($h)===md5('ab')); var_dump($h); try { var_dump((array)$h); $h->x=1; } catch (Throwable $e) { echo $e->getMessage(),"\n"; }
