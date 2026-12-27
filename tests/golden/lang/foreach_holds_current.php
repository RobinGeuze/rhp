<?php
// foreach over an Iterator holds what current() gave until next().
ob_start(fn ($out) => str_replace(__DIR__ . '/', '', $out));
class D{function __construct(public $n){} function __destruct(){echo "d{$this->n}\n";}}
class I implements Iterator{public $i=0; function current():mixed{return new D($this->i);} function key():mixed{echo "key\n";return $this->i;} function next():void{echo "next\n";$this->i++;} function valid():bool{echo "valid\n";return $this->i<3;} function rewind():void{echo "rewind\n";$this->i=0;}}
foreach(new I as $o){ $o=null; echo "body\n"; } echo "end\n";
foreach(new I as $k=>$o){ $o=null; echo "body\n"; if($k==1) break; } echo "end\n";
foreach(new IteratorIterator(new I) as $o){ $o=null; echo "body\n"; } echo "end\n"; unset($o);
class Ag implements IteratorAggregate{function getIterator():Iterator{return new I;}} foreach(new Ag as $o){ $o=null; echo "body\n"; } echo "end\n";
function gen(){ for($i=0;$i<2;$i++){ yield new D("g$i"); echo "after yield\n"; } } foreach(gen() as $o){ $o=null; echo "body\n"; } echo "end\n";
function f(){ foreach(new I as $o){ $o=null; echo "body\n"; return 5; } } f(); echo "end\n";
try{ foreach(new I as $o){ $o=null; throw new Exception('x'); } }catch(Exception $e){ echo "caught\n"; }
class R implements Iterator{public $i=0; function __construct(public $v){} function current():mixed{return $this->v[$this->i];} function key():mixed{return $this->i;} function next():void{$this->i++;} function valid():bool{return $this->i<count($this->v);} function rewind():void{$this->i=0;}}
foreach(new R([[1],'s',[new D('arr')],fn()=>1,null,[],3,[2]]) as $k=>$o){ echo $k,' ',gettype($o),"\n"; $o=null; }
