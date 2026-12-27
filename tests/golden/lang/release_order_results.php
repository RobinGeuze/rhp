<?php
// What the callee returned or was sent goes with the callee's variables, a
// generator after its contents, and what a failing opcode had made before the
// loop it leaves.
class D{public $n;function __construct($n){$this->n=$n;}function __destruct(){echo "~$this->n\n";}function m(...$a){return $a[0];}function s($a){return $a;}function k($a){return 5;}}
class T extends D{function __destruct(){parent::__destruct();throw new Exception("dt");}}
function gg($x){$l=new D("gl");try{$r=yield $x;yield $r;yield 3;}finally{echo "gf\n";}}
function id($x){return $x;} function g1(){try{yield 1;}finally{echo "gf\n";}}
function ids() { $a = []; for ($i = 0; $i < 6; $i++) { $a[] = new stdClass; } echo implode(',', array_map('spl_object_id', $a)), "\n"; }
try { (function () { (new D("this"))->m(...)(new D("arg")); })(); } catch (Exception $e) { echo $e->getMessage(), "\n"; unset($e); }
ids();
try { (function () { (new D("this"))->s(...)(new D("arg")); })(); } catch (Exception $e) { echo $e->getMessage(), "\n"; unset($e); }
ids();
try { (function () { $x=(new D("this"))->s(...)(new D("arg"));echo "k"; })(); } catch (Exception $e) { echo $e->getMessage(), "\n"; unset($e); }
ids();
try { (function () { $f=(new D("this"))->s(...);$f(new D("arg"));echo "k"; })(); } catch (Exception $e) { echo $e->getMessage(), "\n"; unset($e); }
ids();
try { (function () { (new T("this"))->s(...)(new D("arg"));echo "k"; })(); } catch (Exception $e) { echo $e->getMessage(), "\n"; unset($e); }
ids();
try { (function () { $l=new D("l");id((new T("this"))->s(...)(new D("arg")));echo "k"; })(); } catch (Exception $e) { echo $e->getMessage(), "\n"; unset($e); }
ids();
ids();
try { (function () { (function($b){$o=new D("o");})(gg(3)->send(new D(11))); })(); } catch (Exception $e) { echo $e->getMessage(), "\n"; unset($e); }
ids();
try { (function () { (function($b){$o=new D("o");$b=null;echo "k";})(gg(3)->send(new D(11))); })(); } catch (Exception $e) { echo $e->getMessage(), "\n"; unset($e); }
ids();
try { (function () { (function($b){$o=new D("o");})(id(gg(3)->send(new D(11)))); })(); } catch (Exception $e) { echo $e->getMessage(), "\n"; unset($e); }
ids();
try { (function () { (function($b){$o=new D("o");})([gg(3),"send"](new D(11))); })(); } catch (Exception $e) { echo $e->getMessage(), "\n"; unset($e); }
ids();
try { (function () { $g=gg(3);$d=new D("d");$g->send($d);$d=null;echo "k";$g=null;echo "e"; })(); } catch (Exception $e) { echo $e->getMessage(), "\n"; unset($e); }
ids();
try { (function () { gg(3)->send(new D("s"));echo "e"; })(); } catch (Exception $e) { echo $e->getMessage(), "\n"; unset($e); }
ids();
try { (function () { $g=gg(3);$g->current();try{$g->throw(new Exception("x"));}catch(Exception $e){echo "c";unset($e);}echo "e"; })(); } catch (Exception $e) { echo $e->getMessage(), "\n"; unset($e); }
ids();
try { (function () { foreach(g1() as $v){$a=["k"=>clone new T("t")];} })(); } catch (Exception $e) { echo $e->getMessage(), "\n"; unset($e); }
ids();
try { (function () { foreach(g1() as $v){$a=clone new T("t");} })(); } catch (Exception $e) { echo $e->getMessage(), "\n"; unset($e); }
ids();
try { (function () { foreach(g1() as $v){$a=id(clone new T("t"));} })(); } catch (Exception $e) { echo $e->getMessage(), "\n"; unset($e); }
ids();
try { (function () { foreach(g1() as $v){$a=id(new D("p"),clone new T("t"));} })(); } catch (Exception $e) { echo $e->getMessage(), "\n"; unset($e); }
ids();
try { (function () { foreach(g1() as $v){$a=[new D("o"),(new T("t"))->s(new D("r"))];} })(); } catch (Exception $e) { echo $e->getMessage(), "\n"; unset($e); }
ids();
try { (function () { foreach(g1() as $v){$a=[new D("o"),(new T("t"))->s(...)(new D("r"))];} })(); } catch (Exception $e) { echo $e->getMessage(), "\n"; unset($e); }
ids();
try { (function () { foreach(g1() as $v){$a=[new D("o"),call_user_func([new T("t"),"s"],new D("r"))];} })(); } catch (Exception $e) { echo $e->getMessage(), "\n"; unset($e); }
ids();
try { (function () { foreach(g1() as $v){$a=[new D("o"),[new D("r")]+[new T("t")]];} })(); } catch (Exception $e) { echo $e->getMessage(), "\n"; unset($e); }
ids();
try { (function () { foreach(g1() as $v){$a=[new D("o"),[new D("r"),new T("t")][0]];} })(); } catch (Exception $e) { echo $e->getMessage(), "\n"; unset($e); }
ids();
ids();
try { (function () { foreach(g1() as $v){$a=(new T("t"))->n;} })(); } catch (Exception $e) { echo $e->getMessage(), "\n"; unset($e); }
ids();
try { (function () { gg(1)->send(1); })(); } catch (Exception $e) { echo $e->getMessage(), "\n"; unset($e); }
ids();
try { (function () { gg(1)->send(new D("s")); })(); } catch (Exception $e) { echo $e->getMessage(), "\n"; unset($e); }
ids();
try { (function () { $x=gg(1)->send(new D("s"));$x=null; })(); } catch (Exception $e) { echo $e->getMessage(), "\n"; unset($e); }
ids();
try { (function () { id(gg(1))->current(); })(); } catch (Exception $e) { echo $e->getMessage(), "\n"; unset($e); }
ids();
try { (function () { [gg(1),"send"](new D("s")); })(); } catch (Exception $e) { echo $e->getMessage(), "\n"; unset($e); }
ids();
try { (function () { gg(1)->current(...)(); })(); } catch (Exception $e) { echo $e->getMessage(), "\n"; unset($e); }
ids();
try { (function () { gg(new D("y"))->current(); })(); } catch (Exception $e) { echo $e->getMessage(), "\n"; unset($e); }
ids();
try { (function () { gg(new D("y"))->next(); })(); } catch (Exception $e) { echo $e->getMessage(), "\n"; unset($e); }
ids();
try { (function () { $g=gg(new D("y"));$g->current();$g->next();$g=null; })(); } catch (Exception $e) { echo $e->getMessage(), "\n"; unset($e); }
ids();
try { (function () { gg(1)->send(...[new D("s")]); })(); } catch (Exception $e) { echo $e->getMessage(), "\n"; unset($e); }
ids();
try { (function () { gg(1)->send(value: new D("s")); })(); } catch (Exception $e) { echo $e->getMessage(), "\n"; unset($e); }
ids();
