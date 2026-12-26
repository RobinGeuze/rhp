<?php
// ArrayObject's property, dimension, clone, compare and serialize handlers.
set_error_handler(function($n,$m){ echo "[$n] $m\n"; return true; });
function t($n,$f){ echo "--$n: "; try { var_dump($f()); } catch (Throwable $e) { echo get_class($e),': ',$e->getMessage(),"\n"; } }
class AO extends ArrayObject { public static $sp='static'; public $decl=1; public ?int $ty; private $priv='p'; }
$a=new AO(['sp'=>'array','n'=>null,'z'=>0,'decl'=>'arr','priv'=>'apriv'],ArrayObject::ARRAY_AS_PROPS);
t('isset',fn()=>[isset($a->sp),isset($a->n),isset($a->z),empty($a->z),empty($a->sp),isset($a->nope),isset($a->decl),isset($a->priv)]);
t('read',fn()=>[$a->sp,$a->decl,$a->priv,$a->nope,$a->nope??'d',$a->z??'d']);
t('write',function() use($a){ $a->sp='inst'; $a->new=5; $a->arr['x']['y']=1; $a->arr['x']['z']??=7; $a->new++; $a->new.='s'; $a->miss.='q'; $a->cnt++; $a->ty=3; $a->decl=2; return [$a['sp'],AO::$sp,$a]; });
t('ref',function() use($a){ $r=&$a->rr; $r=9; $q='bound'; $a->bb=&$q; $q='changed'; return [$a['rr'],$a['bb'],$a->bb]; });
t('unset',function() use($a){ unset($a->sp,$a->arr['x']['y'],$a->nope); unset($a->decl); return [$a->decl, isset($a->sp), $a->arr]; });
t('pe',fn()=>[property_exists($a,'n'),property_exists($a,'nono'),property_exists($a,'z')]);
t('nested obj',function() use($a){ $a->o=new stdClass; $a->o->x=1; $a->o->y['k']=2; return $a->o; });
t('undef nested',function() use($a){ $a->qq->x=1; });
class OG extends ArrayObject { function offsetGet($k):mixed { echo "get($k)"; return parent::offsetGet($k);} function offsetSet($k,$v):void { echo "set($k)"; parent::offsetSet($k,$v);} function offsetExists($k):bool { echo "has($k)"; return parent::offsetExists($k);} function offsetUnset($k):void { echo "unset($k)"; parent::offsetUnset($k);} }
$o=new OG(['a'=>1,'n'=>null],2);
t('og',function() use($o){ $o->a; $o->b=2; $o->b++; $o->b.='x'; $o->c['d']=1; isset($o->a); isset($o->n); empty($o->n); $o->n??5; unset($o->b); $r=&$o->a; $r=7; return $o; });
t('ogd',function() use($o){ $o['a']; $o['b']=2; $o['b']++; $o['b'].='x'; $o['c']['d']=1; isset($o['a']); isset($o['n']); empty($o['n']); $o['n']??5; unset($o['b']); $o[]=3; return $o; });
t('ogapp',function() use($o){ $o[][1]=3; });
t('flags',function(){ $a=new ArrayObject([1],3); $b=new ArrayObject($a); $c=new ArrayObject($a,0); $d=new ArrayObject([5]); $d->exchangeArray($a); $e=new ArrayIterator($a); return [$b->getFlags(),$c->getFlags(),$d->getFlags(),$e->getFlags(),$a->getIterator()->getFlags()]; });
foreach ([new SplFixedArray(3),new DateInterval('P1D'),new DateTime('2020-01-01 UTC'),new WeakMap,new SplObjectStorage,function(){},Closure::class] as $x) t('compat',fn()=>count(new ArrayObject($x)));
enum En { case A; } t('enum',fn()=>new ArrayIterator(En::A));
t('enum2',fn()=>new AO(En::A));
class P { public $a=1; protected $b=2; private $c=3; public int $t; public $d=4; }
t('objback',function(){ $p=new P; $p->{'5'}='five'; $a=new ArrayObject($p); foreach($a as $k=>$v){ var_dump($k,$v);} $a['a']='A'; $a[7]='seven'; $a['t']='str'; unset($a['d']); $a['b']??'none'; return [count($a),isset($a['b']),isset($a['c']),$a[5],$a['7'],$p,$a->getArrayCopy(),(array)$a,json_encode($a)]; });
t('append obj',function(){ (new ArrayObject(new P))->append(1); });
t('self',function(){ $a=new AO([1,2]); $a->exchangeArray($a); $a->q=1; $a['w']=2; return [$a,count($a),$a->serialize(),serialize($a)]; });
t('selfit',function(){ $a=new AO([1,2]); $a->exchangeArray($a); $a->q=1; foreach($a as $k=>$v) echo "$k "; });
t('ser',function(){ $a=new ArrayObject($i=new ArrayObject([1,2],2),1,'RecursiveArrayIterator'); $a->dyn=1; $s=serialize($a); $u=unserialize($s); $v=new ArrayObject; $v->unserialize($a->serialize()); return [$s,$a->serialize(),$u,$v,$u->getIteratorClass(),$u->getFlags(),$v->getFlags()]; });
t('clone',function(){ $a=new ArrayObject($i=new ArrayObject([1,2],2),1); $b=clone $a; $b[]=3; $c=new ArrayIterator([1,2]); $c->next(); $d=clone $c; $d[]=3; return [$i,$b,$c,$d,$c->current(),$d->current()]; });
t('eq',fn()=>[new ArrayObject([1])==new ArrayObject([1]),new ArrayObject([1])==new ArrayObject([2]),new ArrayObject([1])<=>new ArrayObject([2]),new ArrayObject([1],1)==new ArrayObject([1],2),new ArrayObject([1])==new ArrayIterator([1])]);
