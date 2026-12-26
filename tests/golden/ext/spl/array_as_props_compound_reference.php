<?php
set_error_handler(function ($n, $m) { echo $m, "\n"; return true; });
$x='x';$n=1;$arr=[1];
$ao=new ArrayObject(['s'=>&$x,'n'=>&$n,'a'=>&$arr,'p'=>5,'u'=>null],ArrayObject::ARRAY_AS_PROPS);
$ao->s.='y'; $ao->n+=5; $ao->n++; ++$ao->n; $r=$ao->n--; $ao->a[]=2; $ao->u??='d'; $ao->p*=2;
var_dump($x,$n,$r,$arr,$ao);
$ao['s'].='z';$ao['n']+=1;$ao['n']++; var_dump($x,$n);
$k='n'; $ao->$k-=3; $ao->zz.='new'; $ao->z2++; var_dump($n,$ao);
$z=&$ao->n; $z=100; var_dump($n);
$ai=new ArrayIterator(['s'=>&$x],ArrayIterator::ARRAY_AS_PROPS); $ai->s.='q'; $ai->s=7; var_dump($x);
class AO extends ArrayObject{ public $d=1; function offsetGet($o):mixed{echo "get $o\n";return parent::offsetGet($o);} function offsetSet($o,$v):void{echo "set $o\n";parent::offsetSet($o,$v);}}
$b=new AO(['s'=>&$x],2); $b->s=1; $b->s.='w'; $b->d.='1'; $b->s++; var_dump($x,$b);
