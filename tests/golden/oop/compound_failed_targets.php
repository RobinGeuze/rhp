<?php
set_error_handler(function($n, $m) { echo "$m\n"; return true; });
class A { public mixed $m = 7; public bool $b = true; public string|bool $sb = true; public ?float $nf = 2.5; public int|float $if = 2.5; public null|false|int $fi = 3; public array|false $af = false; public readonly int $ro; public int $h = 3 { get => $this->h; set { $this->h = $value; } } private(set) int $ps = 4; public static ?int $st = 9; public $arr = [5];
 function __construct(){ $this->ro = 5; } function in(){ $this->h %= 0; } function ro(){ $this->ro %= 0; } }
function t($l, $fn) { try { $fn(); } catch (\Throwable $e) { do { echo $l, ': ', get_class($e), ': ', $e->getMessage(), ' @', $e->getLine(), "\n"; } while ($e = $e->getPrevious()); } }
foreach (['m','b','sb','nf','if','fi','af','h','ps'] as $p) foreach (['%= 0','<<= -1','+= []','/= 0','.= new stdClass'] as $op) {
  $o = new A; t("$op $p", eval("return function() use (\$o) { \$o->$p $op; };")); var_dump($o->$p);
  if ($p === 'h' || $p === 'ps') continue;
  $o = new A; $q =& $o->$p; t("ref $op $p", eval("return function() use (&\$q) { \$q $op; };")); var_dump($o->$p); unset($q);
}
$o = new A; t('ro', fn() => $o->ro()); var_dump($o->ro);
$o = new A; t('in', fn() => $o->in()); var_dump($o->h);
class B { public int $i = 5; public float $f = 5.0; } 
class B2 { public int $i = 5; public int|float $f = 5; } 
$b = new B2; $b->f =& $b->i; t('two', function() use ($b) { $b->i %= 0; }); var_dump($b);
$o = new A; $o->arr[0] = 4; $b = new B; $o->arr[0] =& $b->i; t('el', function() use ($o) { $o->arr[0] %= 0; }); var_dump($o->arr, $b->i);
$b = new B; $l = [1, &$b->i]; t('el2', function() use (&$l) { $l[1] <<= -2; }); var_dump($l);
$g =& A::$st; t('gl', function() { global $g; $g %= 0; }); var_dump(A::$st); A::$st = 4; t('gl2', function() { $GLOBALS['g'] %= 0; }); var_dump(A::$st);
unset($g); A::$st = 4; t('st', function() { A::$st %= 0; }); var_dump(A::$st);
set_error_handler(function($n, $m) { throw new Exception($m); });
$b = new B; t('undef', function() use ($b) { $b->i %= $undef; }); var_dump($b->i);
$b = new B; t('undef2', function() use ($b) { $b->i += $undef; }); var_dump($b->i);
$b = new B; t('dep', function() use ($b) { $b->i %= 2.5; }); var_dump($b->i);
$b = new B; t('lead', function() use ($b) { $b->i += "5 apples"; }); var_dump($b->i);
$b = new B; t('lead2', function() use ($b) { $b->i *= "apples"; }); var_dump($b->i);
$b = new B; t('conc', function() use ($b) { $b->i .= []; }); var_dump($b->i);
$b = new B; t('nested', function() use ($b) { $x = [$b]; $x[0]->i %= 0; }); var_dump($b->i);
