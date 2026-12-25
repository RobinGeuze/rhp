<?php
$n=new BcMath\Number('0.00'); $m=new BcMath\Number('1.5');
var_dump(empty($n->value),empty($n->scale),isset($n->value),isset($n->scale),empty($m->value),empty($m->scale),empty($n->nope),isset($n->nope),$n->value??'d', $n->value?:'t');
foreach([fn()=>$m->value='3',fn()=>$m->scale=3,function()use($m){unset($m->value);},function()use($m){unset($m->nope);},fn()=>$m->nope=1,function()use($m){$m->value.='1';},function()use($m){$m->scale++;},function()use($m){$r=&$m->value;},function()use($m){$m->value[]=1;},fn()=>clone($m,['value'=>'3']),function()use($m){foreach($m as $k=>&$v)var_dump($k);},function()use($m){foreach($m as $k=>$v)var_dump($k);}, fn()=>(new ReflectionProperty($m,'value'))->setValue($m,'3'),fn()=>(new ReflectionProperty($m,'value'))->getValue($m),fn()=>(new ReflectionProperty($m,'value'))->isInitialized($m),fn()=>serialize($m),fn()=>unserialize(serialize($m)),fn()=>var_export($m,true),fn()=>(array)$m,fn()=>get_object_vars($m),fn()=>json_encode($m),fn()=>$m==new BcMath\Number('1.50'),fn()=>(string)new ReflectionClass($m)] as $i=>$f){
 try{echo $i,' ';var_dump($f());}catch(Throwable $e){echo get_class($e),': ',$e->getMessage(),"\n";}
}
var_dump($m);
$r=new ReflectionClass($m);var_dump($r->isReadOnly(),$r->getModifiers());foreach($r->getProperties() as $p)echo $p," ",$p->getModifiers()," ",var_export($p->hasHooks(),1),var_export($p->isVirtual(),1),var_export($p->isPromoted(),1),"\n";
