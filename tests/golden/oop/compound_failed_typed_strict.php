<?php declare(strict_types=1);
set_error_handler(function($n, $m) { echo "$m\n"; return true; });
class A { public int $i = 5; public float $f = 1.5; public ?int $n = 5; public $u = 7; public int|string $is = 5; public static int $s = 5; public string $str="ab"; public array $a=[1]; }
function t($l, $fn) { try { $fn(); } catch (\Throwable $e) { do { echo $l, ': ', get_class($e), ': ', $e->getMessage(), "\n"; } while ($e = $e->getPrevious()); } }
foreach (['%=' => 0, '<<=' => -1, '>>=' => -1, '/=' => 0, '+=' => [], '-='=>[], '*='=>[], '**='=>[], '|='=>[], '&='=>[],'^='=>[]] as $op => $r) {
  foreach (['i','f','n','u','is','str','a'] as $p) {
    $o = new A;
    t("$op $p", eval("declare(strict_types=1); return function() use (\$o, \$r) { \$o->$p $op \$r; };"));
    echo "  "; var_dump($o->$p);
    $o = new A; $q =& $o->$p;
    t("ref $op $p", eval("declare(strict_types=1); return function() use (&\$q, \$r) { \$q $op \$r; };"));
    echo "  "; var_dump($o->$p);
    unset($q);
    $o = new A; $q =& $o->$p;
    t("propref $op $p", eval("declare(strict_types=1); return function() use (\$o, \$r) { \$o->$p $op \$r; };"));
    echo "  "; var_dump($o->$p);
    unset($q);
    $v = (new A)->$p;
    t("local $op $p", eval("declare(strict_types=1); return function() use (&\$v, \$r) { \$v $op \$r; };"));
    echo "  "; var_dump($v);
    $arr = [(new A)->$p];
    t("dim $op $p", eval("declare(strict_types=1); return function() use (&\$arr, \$r) { \$arr[0] $op \$r; };"));
    echo "  "; var_dump($arr[0]);
    $loc = eval("declare(strict_types=1); return function() use (\$r,\$p) { \$x=(new A)->\$p; try { \$x $op \$r; } catch (\\Throwable) {} return \$x; };");
    echo "  "; var_dump($loc());
  }
  A::$s = 5;
  t("static $op", eval("declare(strict_types=1); return function() use (\$r) { A::\$s $op \$r; };"));
  echo "  "; var_dump(A::$s);
}
