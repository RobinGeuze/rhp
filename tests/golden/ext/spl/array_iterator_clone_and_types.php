<?php
// A cloned ArrayIterator goes on with the same storage; type errors.
$a=new ArrayIterator([1,2,3],1); $a->next(); $b=clone $a; var_dump($b->key(),$a->key()); $a[]=3; $b['x']=4; var_dump(count($a), count($b), $b->getArrayCopy()); foreach($b as $k=>$v) echo $k,'=>',$v,' '; echo "\n"; unset($a[0]); var_dump(isset($b[0])); $c=clone $b; $c['q']=1; var_dump(count($a)); echo serialize($c),"\n"; unset($a,$b); var_dump(count($c));
$o=new ArrayObject([1]); $p=clone $o; $p[]=1; var_dump(count($o));
$ri=new RecursiveArrayIterator([1,[2,3]]); $r2=clone $ri; foreach(new RecursiveIteratorIterator($r2) as $v) echo $v,' ';
class X extends ArrayIterator { public $z=1; } $x=new X([5]); $y=clone $x; $y->z=2; $y->append(6); echo serialize([$x, $y]), ' '; var_dump($x == $y);
foreach([5,null,"x",true,1.5,[1],new stdClass] as $v) foreach(['ArrayObject','ArrayIterator'] as $c) { try { @new $c($v); echo "ok "; } catch(TypeError $e) { echo $e->getMessage(),"\n"; } }
try { (new ArrayObject)->exchangeArray(5); } catch(TypeError $e) { echo $e->getMessage(),"\n"; }
foreach([5,null,new stdClass] as $v) foreach(['iterator_count','iterator_to_array'] as $c) { try { $c($v); echo "ok "; } catch(TypeError $e) { echo $e->getMessage(),"\n"; } }
try { iterator_to_array([1],new stdClass); } catch(TypeError $e) { echo $e->getMessage(),"\n"; } var_dump(iterator_to_array([3=>1],0),iterator_count([1,2]));
