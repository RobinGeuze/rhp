<?php
// A foreach that fails to start, or stops: what goes first, by the handles that come free.
function ids(){$a=[];for($i=0;$i<4;$i++)$a[]=new stdClass;echo implode(',',array_map('spl_object_id',$a)),"\n";}
function thr(){throw new Exception("thr");}
function f($x){if($x)thr();yield 1;yield 2;thr();}
function w($k){ if($k==0){try{foreach(f(0) as $q){}}catch(Exception $e){}}
 if($k==1){foreach(f(0) as $q){}}
 if($k==2){foreach(f(1) as $q){}}
 if($k==3){foreach(f(0) as $q){thr();}}
 if($k==4){try{foreach(f(0) as $q){thr();}}catch(Exception $e){}}
 if($k==5){foreach(f(0) as $q){return;}}
 if($k==6){foreach(f(0) as $q){break;}}
 if($k==7){foreach(new ArrayIterator([1,2]) as $q){thr();}}
 if($k==8){foreach(new ArrayObject([1,2]) as $q){break;}}
 if($k==9){foreach(new ArrayObject([1,2]) as $q){}}
}
for($i=0;$i<10;$i++){echo "$i ";try{w($i);}catch(Exception $e){unset($e);}ids();}

class D{public $n;function __construct($n){$this->n=$n;}function __destruct(){echo "~$this->n#",spl_object_id($this),"\n";}}
class I implements Iterator{public $k=0;public $d;function __construct(public $at){$this->d=new D('i');}
function rewind():void{if($this->at==1)thr();}function valid():bool{if($this->at==2)thr();return $this->k<2;}function current():mixed{if($this->at==3)thr();return 1;}function key():mixed{if($this->at==4)thr();return 1;}function next():void{$this->k++;if($this->at==5)thr();}}
class A implements IteratorAggregate{public $d;function __construct(public $i){$this->d=new D('a');}function getIterator():Iterator{return $this->i?new I($this->i-1):thr();}}
for($i=0;$i<7;$i++){echo "I$i\n";try{foreach(new I($i) as $k=>$v);}catch(Exception $e){unset($e);}ids();}
for($i=0;$i<8;$i++){echo "A$i\n";try{foreach(new A($i) as $k=>$v);}catch(Exception $e){unset($e);}ids();}
function aggregate($i){foreach(new A($i) as $k=>$v);}
for($i=0;$i<8;$i++){echo "W$i\n";try{aggregate($i);}catch(Exception $e){unset($e);}ids();}
