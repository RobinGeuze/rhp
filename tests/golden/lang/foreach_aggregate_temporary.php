<?php
// The aggregate of a foreach goes after the iterator's rewind() and first valid().
class I extends ArrayIterator{function rewind():void{echo "rewind\n";parent::rewind();}function valid():bool{echo "valid\n";return parent::valid();}function current():mixed{echo "cur\n";return parent::current();}function __destruct(){echo "~I\n";}}
class A implements IteratorAggregate{function getIterator():Iterator{echo "get\n";return new I([1]);}function __destruct(){echo "~A\n";}}
class B implements IteratorAggregate{function getIterator():Iterator{echo "getB\n";return new A;}function __destruct(){echo "~B\n";}}
class C extends B{function getIterator():Iterator{echo "getC\n";return (new A)->getIterator();}}
foreach(new A as $v)echo "body\n"; echo "--\n";
foreach(new C as $v)echo "body\n"; echo "--\n";
foreach(new I([1]) as $v)echo "body\n"; echo "--\n";
$a=new A;foreach($a as $v){$a=null;echo "body\n";} echo "--\n";
iterator_to_array(new A);
