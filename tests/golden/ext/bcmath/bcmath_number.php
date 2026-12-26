<?php
// BcMath\Number: properties, handlers, conversions, parameter errors.
use BcMath\Number;

set_error_handler(function ($no, $msg) { echo "E$no: $msg\n"; return true; });

$n = new Number("1.50");
var_dump(get_object_vars($n)); var_export($n); echo json_encode($n), "\n"; print_r($n);
foreach ($n as $k => $v) var_dump($k, $v);
var_dump(empty($n->value), isset($n->foo), isset($n->value));
function t(callable $f): void { try { var_dump($f()); } catch (Throwable $e) { echo $e::class, ': ', $e->getMessage(), "\n"; } }
t(function() use ($n) { $n->value .= "1"; });
t(function() use ($n) { $n->scale++; });
t(function() use ($n) { $x = &$n->value; $x = "7"; return $n; });
t(function() use ($n) { $n->value[0] = "1"; });
t(function() use ($n) { return clone($n, ['value' => '5']); });
t(fn() => new Number(null)); t(fn() => new Number(true)); t(fn() => new Number([])); t(fn() => new Number(1e30)); t(fn() => new Number(NAN));
t(fn() => $n + true); t(fn() => true + $n); t(fn() => $n + 1e30); t(fn() => "x" * $n); t(fn() => $n - "y"); t(fn() => $n & 1); t(fn() => $n . "a"); t(fn() => ~$n); t(fn() => -$n); t(fn() => +$n);
t(fn() => $n == 1.5); t(fn() => $n == "1.5"); t(fn() => $n == true); t(fn() => $n < null); t(fn() => [$n] == ["1.500"]); t(fn() => max($n, "1.6", 1)); t(fn() => array_sum([$n, 1, "2.25"])); t(fn() => in_array("1.5", [$n])); t(fn() => array_product([$n, $n]));
t(fn() => $n->round(1, null)); t(fn() => $n->round(mode: RoundingMode::HalfOdd)); t(fn() => $n->add(1, -1)); t(fn() => $n->add("z", -1)); t(fn() => $n->add([], "x")); t(fn() => $n->divmod(1, 2147483648)); t(fn() => bcround("1", 2147483648)); t(fn() => bcround("1", 2, 5)); t(fn() => bcround("x", 2147483648));
t(fn() => (new ReflectionClass($n))->newInstanceWithoutConstructor());
t(function() use ($n) { $m = $n; $m++; $m += 2; $m **= 2; return [$m, $n]; });
t(fn() => unserialize('O:13:"BcMath\Number":2:{s:5:"value";s:3:"1.0";s:1:"x";i:1;}'));
t(fn() => (int)$n); t(fn() => (float)$n); t(fn() => intdiv($n, 1)); t(fn() => abs($n)); t(fn() => (array)$n); t(fn() => (object)$n === $n); t(fn() => bcadd($n, $n)); t(fn() => number_format($n)); t(fn() => array_key_exists('value', (array)$n)); t(fn() => property_exists($n, 'value')); t(fn() => (string)new Number("-0.000")); t(fn() => serialize(new Number("-0.010"))); t(fn() => range($n, 3)); t(fn() => $n % 1); t(fn() => new Number("5") <=> new Number("5.0")); t(fn() => new Number(5)->pow(new Number("1.5"))); t(fn() => pow(new Number("0"), -1)); t(fn() => $n ** "99999999999999999999"); t(fn() => new Number("1.0000000001") ** 999999999);
