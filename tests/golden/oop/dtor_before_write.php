<?php
// Objects released in every way an instruction can, right before a write to an
// element or a property: the destructor runs before the write's next statement.
set_error_handler(function ($no, $msg) { echo "[$msg] "; return true; });
class D { public $x; public $a=[]; public ?D $d=null; static $s; function __construct(public $n){} function __destruct(){ echo "~$this->n "; } function me(){return $this;} function __get($k){return new D("get$k");} function __toString(){return "str";} function __invoke(){return new D('inv');} }
function mk($n){return new D($n);} function eat($x){} function arr($n){return [new D($n)];} function gen(){ $g=new D('gen'); yield 1; yield new D('y'); }
class T { public ?string $s=null; public int|float $n=1; public mixed $m=1; public string $t='a'; public $u=1; }
class It implements IteratorAggregate, ArrayAccess, Countable { function getIterator():Iterator{return new ArrayIterator([new D('it')]);} function offsetGet($o):mixed{return new D('og');} function offsetSet($o,$v):void{} function offsetExists($o):bool{return true;} function offsetUnset($o):void{} function count():int{return 1;} }
function main(){
  $keep=new D('KEEP'); $a=[0,0]; $it=new It; $o=new stdClass;
  $ops=[
  'mk("t");','mk("t")->n;','$x=mk("t")->n;','eat(mk("e"));','arr("r")[0];','$x=arr("r")[0]->n;','(string)mk("s");','$x="a".mk("c");','$x=mk("cmp")==1;','$x=!mk("not");','$x=[mk("l"),1][1];','[$x]=arr("d");$x=1;','[,$x]=[mk("d1"),2];',
  'foreach(arr("f") as $v){}$v=1;','foreach(gen() as $v){break;}$v=1;','foreach($it as $v){}$v=1;','$x=mk("cl");$y=clone $x;$x=1;$y=1;','$x=$it[0]->n;','$it[0];','isset($it[0]);','$x=mk("m")->me()->n;','$x=mk("p")->zz;$x=1;','$x=mk("i")();$x=1;',
  '$x=mk("inst") instanceof D;','$x=match(true){default=>mk("mt")};$x=2;','$x=mk("n")??1;$x=1;','$x=(fn()=>mk("fn"))();$x=1;','$x=function() use($a){return mk("clo");};$x();$x=1;','try{throw new Exception(mk("ex"));}catch(Exception $e){}$e=1;','try{eat(mk("t1"),throw new Exception("q"));}catch(Exception $e){$e=1;}',
  '$x=array_map("mk",["am"]);$x=1;','$x=count(arr("cn"));','$x=array_pop($a2);','$b=arr("ap");array_pop($b);','$b=arr("as");array_splice($b,0);','$b=arr("us");unset($b[0]);','$b=arr("ee");$b=[];','$o->p=mk("op");$o->p=1;','$o->p=mk("op");unset($o->p);','$o->l=arr("oa");$o->l[0]=1;','D::$s=mk("st");D::$s=1;','$r=mk("rf");$q=&$r;$r=1;','$r=mk("rf");$q=&$r;unset($q);$r=1;',
  '$g=gen();$g->current();$g=1;','$x=gen();$x->current();$x->next();$x=1;','$c=mk("cy");$c->x=$c;$c=1;gc_collect_cycles();','$w=WeakReference::create(mk("wr"));$x=$w->get();','$w=new WeakMap;$k=mk("wk");$w[$k]=mk("wv");$k=1;$w=1;','print(mk("pr"));','$x=[...arr("sp")];$x=1;','$x=mk("sc")->a["q"]??5;','$x=empty(mk("em")->n);','$x="{$it[0]}";','$x=mk("cc")->n.mk("cd")->n;','list("k"=>$x)=["k"=>mk("lk")];$x=1;','$x=mk("te")?1:2;','$x=mk("and")&&mk("an2");','$x=(array)mk("ca");$x=1;','$x=(object)arr("co");$x=1;','$s=new SplObjectStorage;$s[mk("so")]=mk("sv");$s=1;','$ao=new ArrayObject(arr("ao"));$ao[0]=1;$ao=1;','static $z;$z=mk("sz");$z=1;','$x=mk("ty")<=>mk("tz");','$x=compact("a");$x=1;','$f=mk("ff")->me(...);$f=1;','usort($a3,fn($p,$q)=>0);','$x=serialize(mk("se"));','$x=unserialize(serialize(mk("un")));$x=1;','$x=var_export(mk("ve"),true);','$x=spl_object_id(mk("id"));','$b=[1,mk("ds")];[$p,$q2]=$b;$b=1;$q2=1;','$b=["k"=>arr("nn")];$b["k"][0]=2;','$b=["k"=>arr("nm")];$b["k"]=2;','$d=mk("dd");$d->d=mk("de");$d->d=null;$d=1;','eval("mk(\'ev\');");','ob_start();mk("ob");ob_end_flush();',
  ];
  foreach($ops as $i=>$op){ foreach(['$z9[0]=1;','$z9[]=1;','$keep->a["k"]=1;','$keep->x=1;','D::$s=1;',
    '$t->s.="z";','$t->n+=0.5;','$t->m.="z";','$t->t.="z";','$t->u+=1;'] as $w){ $z9=[0]; $t=new T; $a2=[]; $a3=[1,2]; echo $i,' ',$op,$w,' :: '; try{ eval(" $op $w echo '| ';"); }catch(Error $e){echo get_class($e);} echo "\n"; } }
}
main();
