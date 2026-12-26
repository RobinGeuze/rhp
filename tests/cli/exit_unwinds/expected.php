<?php
// `exit` leaves each frame as an exception does, without its finally blocks:
// what the frames hold is destructed before the shutdown functions run.
if ($argc == 1) {
    foreach (array_merge(range(0, 11), range(13, 28)) as $n) {
        foreach ([0, 32] as $handler) {
            echo "$n", $handler ? "h" : "", ": ";
            passthru(escapeshellarg(PHP_BINARY) . " -n -d html_errors=0 " . escapeshellarg(__FILE__) . " " . ($n | $handler), $st);
            echo " [$st]
";
        }
    }
    exit;
}
class D{function __construct(public $n,public $x=null){} function __destruct(){echo "~{$this->n} "; if($this->x) ($this->x)();}}
class C{ function __construct($w){ $z=new D('ctorlocal'); exit; } function __destruct(){echo "~C ";} }
class It implements IteratorAggregate{ function getIterator():Iterator{ $q=new D('it'); exit; } }
function bye(){ $l=new D('bye'); exit(5); }
function thr($e){ return function() use($e){ throw new Exception($e); }; }
$w=(int)$argv[1];
register_shutdown_function(function(){echo "sd "; if ($GLOBALS['w'] == 28) echo error_reporting(), ' ';});
if($w&32) set_exception_handler(function($e){echo "H:",$e->getMessage()," ";});
$g=new D('g');
switch($w&31){
case 0: $f=function(){ $a=new D('a'); $b=new D('b'); bye(); }; $f(); break;
case 1: (function(){ $a=new D('a',thr('x')); $b=new D('b'); bye(); })(); break;
case 2: (function(){ $a=new D('a',function(){ exit(7); }); $b=new D('b'); bye(); })(); break;
case 3: (function(){ $a=new D('a'); try { bye(); } finally { echo "FIN "; } })(); break;
case 4: usort($GLOBALS['arr'] = [3,1,2] ? $arr2=[3,1,2] : $arr2, function($a,$b){ $k=new D('cmp'); exit; }); break;
case 5: (function(){ $a=new D('a'); $x=[3,1]; usort($x,function($a,$b){ $k=new D('cmp'); exit; }); })(); break;
case 6: (function(){ $gen=(function(){ $i=new D('gen'); try{ yield 1; exit; } finally { echo "GF "; } })(); foreach($gen as $v) { $o=new D('o'); } })(); break;
case 7: (function(){ $q=new D('q'); new C(new D('arg')); })(); break;
case 8: (function(){ $q=new D('q'); foreach(new It as $z); })(); break;
case 9: (function(){ static $s; $s=new D('static'); $q=new D('q'); $c=function() use($q){ exit; }; $c(); })(); break;
case 10: (function(){ $q=new D('q'); $q->self=$q; exit; })(); break;
case 11: (function(){ $q=new D('q'); echo new D('tmp')->n . bye(); })(); break;
case 12: (function(...$v){ $q=new D('q'); bye(); })(new D('v1'),new D('v2')); break;
case 13: (function(){ $a=new D('a'); eval('$ev=new D("ev"); bye();'); })(); break;
case 14: (function(){ $GLOBALS['g']=new D('g2'); global $g; $q=$g; exit; })(); break;
case 15: (new Fiber(function(){ $a=new D('fib'); exit; }))->start(); break;
case 16: (function(){ $a=new D('a'); $f=new Fiber(function(){ $a=new D('fib'); Fiber::suspend(); }); $f->start(); exit; })(); break;
case 17: (function(){ $a=new D('a'); trigger_error("x",E_USER_ERROR); })(); break;
case 18: (function(){ $a=new D('a',function(){ echo "in:",count(debug_backtrace())," "; }); $b=1; bye(); })(); break;
case 19: (function(){ $a=new D('a'); ob_start(function($b){ return "[$b]"; }); echo "buf"; exit; })(); break;
case 20: spl_autoload_register(function($c){ $a=new D('al'); exit; }); (function(){ $a=new D('a'); new Nope; })(); break;
case 21: set_error_handler(function(){ $a=new D('eh'); exit; }); (function(){ $a=new D('a'); echo $undef; })(); break;
case 22: (function(){ $a=new D('a'); $x=new D('b',function(){exit;}); $x=null; echo "no"; })(); break;
case 23: (function($p){ $p=0; $a=new D('a'); $arr=[new D('e1'),new D('e2')]; exit; })(new D('p')); break;
case 24: $l1=new D('l1'); exit; 
case 25: (function(){ $a=new D('a',function(){ echo "undef: $nope "; }); $b=new D('b'); bye(); })(); break;
case 26: include __DIR__ . '/exit.inc'; break;
case 28: @(function(){ $a=new D('a'); bye(); })(); break;
case 27: (function(){ $a=new D('a'); include __DIR__ . '/exit.inc'; })(); break;
}
echo "end";
