<?php
// The order in which globals that hold each other go at the end.
class D{ public $o; function __construct(public $n,$o=null){ $this->o=$o; } function __destruct(){ echo "~{$this->n} "; } function set($o){ $this->o=$o; } }
$a=new D('a'); $b=new D('b'); $b->o=$a; $c=new D('c'); $d=new D('d'); $d->set($c); $e=new D('e'); $f=new D('f',$e); $m='set'; $g=new D('g'); $h=new D('h'); $h->$m(o:$g);

