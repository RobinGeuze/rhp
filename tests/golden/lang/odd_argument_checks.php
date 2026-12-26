<?php
// Checks of arguments that php makes in odd places.
ob_start(fn ($out) => str_replace(__DIR__ . "/", "", $out));
$w=function($l,$x){ echo "$l: "; try{ echo json_encode($x()),"\n"; }catch(Throwable $e){ echo '  ',get_class($e),': ',$e->getMessage(),"\n",$e->getTraceAsString(),"\n"; } };
foreach ([fn($a,$b)=>1, fn(int $a)=>1] as $f) {
spl_autoload_register($f);
foreach([fn()=>class_exists("Q"),fn()=>array_map("class_exists",["Q"]),fn()=>new Q, fn()=>Q::x(), fn()=>Q::X, fn()=>Q::$x, fn()=>interface_exists("Q"),fn()=>is_callable("Q::x"),fn()=>new ReflectionClass("Q")] as $i=>$g) $w($i,$g);
spl_autoload_unregister($f);
}
$x=['array'=>[2,1]]; $f='array_push'; var_dump($f(...$x),$x); var_dump(array_push(...$x));var_dump(sort(...$x),$x); $f='sort'; $x=['array'=>[2,1]]; var_dump($f(...$x),$x);
var_dump(end(...$x), array_push(...['array'=>[1]]), $f(...['array'=>[2,1]]), array_multisort(...['array'=>$x['array']]));
$v=[3]; var_dump(array_push(...['array'=>&$v])); $f='array_push'; var_dump($f(...['array'=>&$v]));
set_error_handler(function($n,$m){echo "[$m]\n";});
var_dump(boolval(NAN)); $f='boolval'; var_dump($f(NAN)); var_dump(array_map('boolval',[NAN]));
$a=[1]; var_dump(key_exists(1.5,$a), key_exists(null,$a)); var_dump(array_key_exists(1.5,$a));
$a=[1,2]; var_dump(array_splice($a,0,1,NAN)); settype($n,'bool'); $n=NAN; var_dump(settype($n,'bool'));
foreach ([[], STDIN] as $k) { try { var_dump(key_exists($k, [1, 2])); } catch (TypeError $e) { echo $e->getMessage(), "\n"; } }
function named(&$a, $b = 5, ...$r) {}
foreach (['named', fn ($p, $q, ...$r) => 1] as $f) { try { $f(...['array' => [2, 1], 'c' => 3]); } catch (Error $e) { echo $e->getMessage(), "\n", $e->getTraceAsString(), "\n"; } }
var_dump((function () { $x = [3, 1, 2]; array_multisort(...(function () { yield [2, 1]; })()); return $x; })());
enum E: string { case A = 'a'; }
unserialize("E:4:\"E:N\xff\";");
try { sprintf("%\xff", 1); } catch (ValueError $e) { echo bin2hex($e->getMessage()), "\n"; }
try { new ArrayObject([], 0, "no\xff"); } catch (TypeError $e) { echo bin2hex($e->getMessage()), "\n"; }
