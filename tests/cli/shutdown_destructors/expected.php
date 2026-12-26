<?php
// An exception from a destructor at shutdown goes to the exception handler,
// and the other destructors run; without one (or when the handler throws or
// exits) none runs any more.
if ($argc == 1) {
    foreach ([0, 1, 2, 4, 8, 9, 16, 17, 32, 33, 36, 49, 64, 65, 73] as $n) {
        echo "$n: ";
        passthru(escapeshellarg(PHP_BINARY) . " -n -d html_errors=0 " . escapeshellarg(__FILE__) . " $n", $st);
        echo " [$st]
";
    }
    exit;
}
class A{function __construct(public $n,public $f=null){} function __destruct(){echo "~{$this->n} "; if($this->f) ($this->f)();}}
$t=function(){throw new Exception('d');}; $x=function(){exit(6);};
$w=(int)$argv[1];
if($w&1) set_exception_handler(function($e){echo "H ";});
if($w&2) set_exception_handler(function($e){echo "H2 "; throw new Exception("z");});
if($w&4) set_exception_handler(function($e){echo "H3 "; exit(9);});
register_shutdown_function(function(){ echo "sd1 "; if($GLOBALS['w']&8) throw new Exception('s'); });
register_shutdown_function(function(){ echo "sd2 "; });
$a=new A(0); $b=new A(1,$w&16?$x:$t); $c=new A(2,$w&32?$t:null); $l=[]; $l[0]=new A(4,$t); $l[0]->s=&$l; $l[1]=new A(5); $k=new A(6); $k->o=new A(7,$t); $k2=$k;
ob_start(function($b)use($w){ if($w&64) throw new Exception('ob'); return $b; });
echo "end\n";
