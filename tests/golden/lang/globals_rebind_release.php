<?php
// $GLOBALS['x'] = &$y lets go of the old variable at once.
class D{function __construct(public $n){} function __destruct(){echo "~$this->n\n";}}
$ga=new D(1); function f(){ $c=5; $GLOBALS['ga']=&$c; echo "after\n"; } f(); echo "main\n";
$ga2=[new D(2)]; function g(){ $c=5; $GLOBALS['ga2']=&$c; echo "after\n"; } g();
$ga3=new D(3); $z=1; $GLOBALS['ga3']=&$z; echo "after3\n"; for($i=0;$i<3;$i++) echo $i; echo "end\n";
