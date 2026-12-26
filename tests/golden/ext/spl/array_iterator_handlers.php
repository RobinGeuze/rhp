<?php
// ArrayIterator's position, foreach (by reference too), sorting and offsets.
set_error_handler(function($n,$m){ echo "[$n] $m\n"; return true; });
function t($n,$f){ echo "--$n: "; try { var_dump($f()); } catch (Throwable $e) { echo get_class($e),': ',$e->getMessage(),"\n"; } }
t('it',function(){ $i=new ArrayIterator(['a'=>1,'b'=>2,'c'=>3]); $i->next(); unset($i['b']); var_dump($i->key()); $i['d']=4; $i->next(); $i->next(); $i->next(); $i->next(); var_dump($i->valid(),$i->key(),$i->current()); $i['e']=1; return [$i->valid(),$i->key()]; });
t('mod in loop',function(){ $a=new ArrayObject([1,2,3]); foreach($a as $k=>$v){ echo "$k=>$v "; if($k<6)$a[]=$v*2; if($k==1) unset($a[2]); } return $a; });
t('ref loop',function(){ $a=new ArrayObject([1,2,3]); foreach($a as $k=>&$v){ $v*=2; if($k==0)$a[]=9; } return $a->getArrayCopy(); });
t('ref loop it',function(){ $a=new ArrayIterator(['x'=>1]); foreach($a as &$v){ $v='c'; } return $a; });
class TY { public int $t=2; }
class RO { public function __construct(public readonly int $r=1, public int $t=2, public $u=3) {} }
t('ref ro',function(){ $a=new ArrayIterator(new RO); foreach($a as $k=>&$v){ $v='1'; } });
t('ref typed',function(){ $o=new TY; $a=new ArrayIterator($o); foreach($a as $k=>&$v){ $v='17'; var_dump($o->t); $v='zz'; } });
t('ref ro ao',function(){ $a=new ArrayObject($o=new RO); foreach($a as $k=>&$v){ $v='1'; } return $o; });
class UI extends ArrayIterator { function current():mixed { return 'u'.parent::current(); } }
t('ui',function(){ $a=new ArrayObject([1,2],0,'UI'); foreach($a as $k=>$v) echo "$k=>$v "; });
class CI extends ArrayIterator { public $p=5; public int $z; function __construct($x){ echo 'ctor'; } }
t('ci',function(){ $a=new ArrayObject([1,2],2,'CI'); return $a->getIterator(); });
class Agg implements IteratorAggregate { function __construct(public $i){} function getIterator():Iterator { return $this->i; } }
t('seek',function(){ $i=new ArrayIterator([1,2,3]); $i->seek(2); echo $i->current(); try { $i->seek(3);} catch(Exception $e){ echo $e->getMessage(); } var_dump($i->valid()); $i->seek(-1); });
t('sort',function(){ $a=new ArrayObject([3,1,2]); $a->uasort(function($x,$y) use($a){ static $n=0; if(!$n++){ foreach(['append'=>[1],'offsetUnset'=>[0],'exchangeArray'=>[[1]],'offsetSet'=>[1,2],'__unserialize'=>[[0,[],[],null]],'unserialize'=>['x:i:0;a:0:{};m:a:0:{}'],'unserialize '=>[''],'asort'=>[]] as $m=>$p) try { $a->{trim($m)}(...$p); echo "$m ok\n"; } catch(Error $e){ echo $m,': ',$e->getMessage(),"\n"; } try { $a[]=1; } catch(Error $e){ echo $e->getMessage(),"\n"; } try { $a[0][1]=1; } catch(Error $e){ echo $e->getMessage(),"\n"; } } return $x<=>$y; }); return $a; });
t('sortobj',function(){ $o=new stdClass; $o->b=2; $o->a=1; $a=new ArrayObject($o); $a->ksort(); $a->asort(); return $o; });
t('sort ex',function(){ $a=new ArrayObject([3,1,2]); try { $a->uasort(function(){ throw new Exception('x'); }); } catch (Exception $e) { echo $e->getMessage(); } $a[]=1; return $a->uasort('nofn'); });
t('keys',function(){ $a=new ArrayObject(['x'=>1]); $a[null]=1; $a[1.5]=1; $a[true]=2; var_dump(isset($a[null]),$a[null]); $n=null; $a[$n]=3; $r=&$n; $a[$r]=4; $a[]=5; return $a; });
foreach (['r'=>fn($a)=>$a[[]],'w'=>function($a){$a[[]]=1;},'i'=>fn($a)=>isset($a[[]]),'u'=>function($a){unset($a[new stdClass]);},'n'=>function($a){ $a[[]][1]=1;},'nu'=>function($a){ unset($a['q']['z']); unset($a[[]]['z']);},'m'=>fn($a)=>$a->offsetExists([]),'q'=>fn($a)=>$a[[]]??1] as $n=>$f) t("bad$n",fn()=>$f(new ArrayObject));
t('undef',fn()=>[(new ArrayObject)['x'],(new ArrayObject)[3],(new ArrayObject(new stdClass))[3]]);
t('rai',function(){ $o=[]; $r=new RecursiveArrayIterator([1,[2,3],new ArrayObject([4]),null],RecursiveArrayIterator::CHILD_ARRAYS_ONLY); foreach(new RecursiveIteratorIterator($r) as $v) $o[]=is_object($v)?'obj':$v; $r->rewind(); $r->next(); var_dump($r->getChildren()->getFlags(), $r->hasChildren()); $r->next(); var_dump($r->hasChildren(),$r->getChildren()); $r->next(); try { $r->getChildren(); } catch(TypeError $e) { echo $e->getMessage(); } $r->next(); var_dump($r->getChildren()); return $o; });
class SR extends RecursiveArrayIterator {} t('sr',function(){ $r=new SR(['k'=>null,'e'=>0,'c'=>new SR([1])]); return [isset($r['k']),empty($r['k']),empty($r['e']),$r['k']??'d',$r['c']->getChildren()]; });
t('dbg',fn()=>[(new ArrayObject([1]))->__debugInfo(), new ArrayIterator(new ArrayObject([1])), (array)new ArrayObject([1],1)]);
t('ve',function(){ var_export(new ArrayObject([1,'a'=>2])); echo json_encode([new ArrayObject([1]),new ArrayObject([1],1)]); });
t('ctor lock',fn()=>new ArrayObject(3)); t('ctor c',fn()=>new ArrayObject([],0,'stdClass')); t('ex',fn()=>(new ArrayObject)->exchangeArray('a'));
t('unser',fn()=>unserialize('O:11:"ArrayObject":4:{i:0;i:0;i:1;a:0:{}i:2;a:0:{}i:3;s:4:"Nope";}')); t('unser2',fn()=>get_object_vars(unserialize('O:11:"ArrayObject":4:{i:0;i:16777216;i:1;N;i:2;a:1:{s:1:"q";i:1;}i:3;N;}'))); t('unser3',fn()=>(new ArrayObject)->unserialize('x:i:0;b:1'));
t('count',function(){ $x=new class([1,2]) extends ArrayObject { function count():int{ return 42; } }; return [count($x),$x->count()]; });
t('gc',function(){ $a=new ArrayObject; $a['me']=$a; unset($a); return gc_collect_cycles(); });
t('ids',function(){ $a=new ArrayObject([1]); foreach($a as $v){ var_dump(new stdClass); } foreach(new ArrayIterator([1]) as $v) var_dump(new stdClass); });
t('assignref',function(){ $a=new ArrayObject; $v=1; $a['x']=&$v; $v=2; $a['y']=$a['x']; $r=&$a['new']; $r=5; return $a; });
t('assignref2',function(){ $a=new ArrayObject; $v=1; $a[]=&$v; });
t('shared',function(){ $a=new ArrayObject([1]); $b=new ArrayObject($a); $a[]=2; $a->exchangeArray([9]); $b[]=8; return [$a,$b]; });
t('static',fn()=>iterator_to_array(new LimitIterator(new ArrayIterator(range(1,9)),2,3)));
$o=[]; foreach(new Agg(new ArrayIterator([1,2])) as $v) $o[]=$v;
$x=new Agg(new ArrayIterator([1,2])); foreach($x as &$v) $v++; unset($v);
foreach (new Agg(new UI([4])) as $v) $o[]=$v;
echo json_encode([$o,$x->i,iterator_to_array(new Agg((new ArrayObject([3]))->getIterator())),[...new ArrayObject([7,8])]]),"\n";
t('agg2',function(){ $x=new Agg(new UI([1,2])); foreach($x as &$v) $v++; });
t('ui ref',function(){ $a=new ArrayObject([1,2],0,'UI'); foreach($a as &$v); });
