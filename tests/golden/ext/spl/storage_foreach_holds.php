<?php
// The same of an SplObjectStorage, and valid() after its last element went.
ob_start(fn ($out) => str_replace(__DIR__ . '/', '', $out));
class D{function __construct(public $n){} function __destruct(){echo "d{$this->n}\n";}}
$s=new SplObjectStorage; for($i=0;$i<3;$i++) $s[new D($i)]=$i;
foreach($s as $k=>$o){ $s->offsetUnset($o); $o=null; echo "after unset $k\n"; } echo "end\n"; var_dump(count($s));
$s=new SplObjectStorage; $l=[]; for($i=0;$i<3;$i++) $s[$l[]=new D($i)]=$i;
foreach($s as $k=>$o){ if($k==2){ unset($s[$o]); var_dump($s->valid());} } var_dump($s->valid(),$s->key());
$s->rewind(); $s->next(); var_dump($s->valid()); unset($s[$l[1]]); var_dump($s->valid()); try{var_dump($s->current());}catch(Throwable $e){echo get_class($e),$e->getMessage(),"\n";}
$s->next(); var_dump($s->valid(),$s->key());
unset($o); $l=[]; echo "x\n"; $s=null; echo "y\n";
