<?php
abstract class tb { abstract function func(); static function st(){ echo "st\n"; } private function pr(){} function in(){ echo "in\n"; } }
class t extends tb { function func(){}
 function go($c) { foreach (['call_user_func','is_callable','array_map','usort','cf'] as $f) { echo "-- $f\n"; try {
   $r = match($f){ 'call_user_func'=>call_user_func($c), 'is_callable'=>var_dump(is_callable($c)), 'array_map'=>array_map($c,[1]), 'usort'=>(function() use($c){$a=[2,1]; return usort($a,$c);})(), 'cf'=>Closure::fromCallable($c) }; }
   catch (\Throwable $e) { do echo get_class($e), ': ', $e->getMessage(), "\n"; while ($e=$e->getPrevious()); } } }
}
$cs = [['x','parent::func'],['x','parent::nope'],['x','parent::pr'],['x','parent::st'],['x','parent::in'],['x','self::func'],['x','self::nope'],'parent::func','parent::nope','self::nope','static::nope','parent::st',['x','tb::func'],['x','zz::func']];
foreach ([0,1] as $h) { if ($h) set_error_handler(function($n,$m){ throw new Exception($m); }); else set_error_handler(function($n,$m){ echo "H $m\n"; return true; });
foreach ($cs as $c) { $o=new t; if (is_array($c)) $c[0]=$o; echo "=== ", is_array($c)?$c[1]:$c, "\n"; $o->go($c); } }
