<?php
// Every kind of temporary in every place that consumes one: when its objects
// are destructed, and which handles come back last.
class D{public $n; function __construct($n){$this->n=$n;} function __destruct(){ echo "~{$this->n}#",spl_object_id($this)," "; } function __toString(){ return 's'; }}
class C{ static $s; }
class H{ public $p; function __construct($p=null){$this->p=$p;} function m(){return $this->p;} function set($x){ $this->p=$x; return $this; } static function s($x){return 1;} }
class A2 implements ArrayAccess{ function offsetGet($o):mixed{ return new D($o); } function offsetSet($o,$v):void{} function offsetExists($o):bool{return true;} function offsetUnset($o):void{} function __get($n){ return new D($n); } function __call($n,$a){ return $a[0]; } static function __callStatic($n,$a){ return $a[0]; } function __invoke($x){ return new D('i'); } }
class E2 extends Exception{ public $v; function __construct($v){ $this->v=$v; } }
function mk($n){ return new D($n); } function gn($n){ $l=new D('g'); yield new D($n); echo 'G'; yield 1; } function th($x){ $l=new D('tl'); throw new Exception('q'); } function tr($x){ try{ throw new Exception('q'); }catch(Exception $e){ return $x; } }
function sh($x,$d=0){ return 0; } function sh3($x,$y){ echo 'S'; return $y; } function vr(...$a){ $l=new D('v'); return $a[1]; } function us($a){ usort($a,fn($p,$q)=>$p->n<=>$q->n); return $a; }
error_reporting(0);
function rs(){ $z=[]; for($i=0;$i<14;$i++){ $o=new stdClass; $z[spl_object_id($o)]=$o; } $o=null; krsort($z); foreach(array_keys($z) as $k) unset($z[$k]); }
$temporaries = [
  'new' => 'new D(\'a\')',
  'arrnew' => '[new D(\'a\')]',
  'two' => '[new D(\'a\'),new D(\'b\')]',
  'fn' => 'mk(\'a\')',
  'fnarr' => '[mk(\'a\')]',
  'nestn' => 'new H(new D(\'a\'))',
  'prop' => '(new H(new D(\'a\')))->p',
  'proparr' => '(new H([new D(\'a\')]))->p',
  'dim' => '[new D(\'a\')][0]',
  'coal' => '(new H(new D(\'a\')))->p ?? 0',
  'ter' => '1 ? new D(\'a\') : 0',
  'elv' => 'new D(\'a\') ?: 0',
  'mat' => 'match(1){1=>new D(\'a\')}',
  'clone' => 'clone (new D(\'a\'))',
  'gen' => 'gn(\'a\')',
  'clos' => '(fn()=>new D(\'a\'))()',
  'asg' => '$x=new D(\'a\')',
  'cast' => '(object)[\'p\'=>new D(\'a\')]',
  'casta' => '(array)(new H(new D(\'a\')))',
  'spread' => '[...[new D(\'a\'),new D(\'b\')]]',
  'meth' => '(new H(new D(\'a\')))->m()',
  'fcc' => 'mk(...)(\'a\')',
  'closobj' => 'function() { return new D(\'z\'); }',
  'dyn' => 'new (\'D\')(\'a\')',
  'ao' => 'new ArrayObject([new D(\'a\')])',
  'aodim' => '(new ArrayObject([new D(\'a\')]))[0]',
  'aa' => '(new A2)[\'a\']',
  'str' => '(string)new D(\'a\')',
  'inst' => 'new D(\'a\') instanceof D',
  'cmp' => 'new D(\'a\')==new D(\'b\')',
  'cmp2' => '[new D(\'a\')]==[new D(\'a\')]',
  'conc' => 'new D(\'a\').new D(\'b\')',
  'magic' => '(new A2)->foo',
  'call' => '(new A2)->foo(new D(\'a\'))',
  'scall' => 'A2::bar(new D(\'a\'))',
  'inv' => '(new A2)(new D(\'a\'))',
  'bif' => 'array_reverse([new D(\'a\'),new D(\'b\')])',
  'bif2' => 'array_map(fn($x)=>new D(\'b\'),[new D(\'a\')])',
  'usort' => 'us([new D(\'b\'),new D(\'a\')])',
  'chain' => '(new H)->set(new D(\'a\'))->set(new D(\'b\'))',
  'nss' => '(new H(new D(\'a\')))?->p?->n',
  'args' => 'sh3(new D(\'a\'),new D(\'b\'))',
  'argsx' => 'sh(new D(\'a\'),new D(\'b\'),new D(\'c\'),new D(\'d\'))',
  'vari' => 'vr(new D(\'a\'),new D(\'b\'))',
  'named' => 'sh3(y:new D(\'a\'),x:new D(\'b\'))',
  'spr' => 'sh3(...[new D(\'a\'),new D(\'b\')])',
  'cuf' => 'call_user_func(\'sh3\',new D(\'a\'),new D(\'b\'))',
  'cufa' => 'call_user_func_array(\'sh3\',[new D(\'a\'),new D(\'b\')])',
  'thr' => 'tr(new D(\'a\'))',
];
$places = [
  'st' => '@;',
  'asg' => '$r=@; echo \'k\'; $r=null;',
  'asg2' => '$r=new D(\'old\'); $r=@; echo \'k\'; $r=null;',
  'echo' => 'echo is_object(@);',
  'if' => 'if(@) echo \'y\';',
  'arg' => 'sh(@); echo \'k\';',
  'arr' => '$r=[1,@,new D(\'e\')]; echo \'k\'; $r=null;',
  'arrk' => '$r=[\'q\'=>@,\'z\'=>new D(\'e\')]; echo \'k\'; $r=null;',
  'prop' => '$h=new H(new D(\'old\')); $h->p=@; echo \'k\'; $h=null;',
  'sprop' => 'C::$s=new D(\'old\'); C::$s=@; echo \'k\'; C::$s=null;',
  'dim' => '$r=[new D(\'old\')]; $r[0]=@; echo \'k\'; $r=null;',
  'ref' => '$r=new D(\'old\'); $q=&$r; $q=@; echo \'k\'; $r=null;',
  'ret' => '(function(){ return @; })(); echo \'k\';',
  'ret2' => '$r=(function(){ $l=new D(\'loc\'); return @; })(); echo \'k\'; $r=null;',
  'fin' => '$r=(function(){ $l=new D(\'loc\'); try{ return @; } finally { echo \'F\'; } })(); echo \'k\'; $r=null;',
  'fe' => 'foreach([@,2] as $v){ echo \'l\'; } echo \'k\'; $v=null;',
  'list' => '[$p,$q]=[@,new D(\'e\')]; echo \'k\'; $p=null; $q=null;',
  'yield' => 'foreach((function(){ $y=yield @; echo \'Y\'; yield 2; })() as $v){ echo \'l\'; } $v=null;',
  'send' => '$g=(function(){ $y=yield; echo \'Y\'; $y=null; yield 2; })(); $g->current(); $g->send(@); echo \'k\'; $g=null;',
  'match' => 'echo match(@){ 1=>1, default=>2 };',
  'sw' => 'switch(@){ default: echo \'d\'; }',
  'coal' => '$r=null; $r??=@; echo \'k\'; $r=null;',
  'plus' => 'try{ $r=@+1; }catch(Error $e){ echo \'E\'; $e=null; } echo \'k\'; $r=null;',
  'unset' => '$r=@; unset($r); echo \'k\';',
  'static' => 'H::s(@); echo \'k\';',
  'newa' => '$h=new H(@); echo \'k\'; $h=null;',
  'closure' => '(function($x){ echo \'c\'; })(@); echo \'k\';',
  'meth' => '(new H)->set(@); echo \'k\';',
  'exc' => 'try{ th(@); }catch(Exception $e){ echo \'c\'; } echo \'k\'; $e=null;',
  'glob' => '$GLOBALS[\'zz\']=@; echo \'k\'; $GLOBALS[\'zz\']=null;',
  'json' => 'echo strlen(json_encode(@));',
  'cnt' => 'echo is_array(@)?\'t\':\'f\';',
  'conc' => '$s=\'a\'; $s.=is_null(@); echo \'k\';',
  'loop' => 'for($i=0;$i<2;$i++){ $r=@; echo \'l\'; } $r=null;',
  'cu' => '$c=(function($x){ return function() use($x){ return 1; }; })(@); echo \'k\'; $c=null;',
  'pr' => 'print is_object(@);',
  'throw' => 'try{ throw new E2(@); }catch(E2 $e){ echo \'c\'; } $e=null;',
  'inst' => 'echo @ instanceof D ? 1:0;',
  'and' => 'echo (@) && new D(\'e\') ? 1:0;',
  'dbl' => 'echo is_object(@),is_object(@);',
];
foreach ($places as $place => $code) {
    echo "== $place\n";
    foreach ($temporaries as $name => $temporary) {
        $body = str_replace('@', "($temporary)", $code) . " echo ' | ', spl_object_id(new stdClass); \$x = null;";
        $f = "f_{$place}_$name";
        eval("function $f() { try { $body } catch (Throwable \$e) { echo get_class(\$e); \$e = null; } }");
        rs(); echo "$name: "; $f(); echo "\n";
    }
}
