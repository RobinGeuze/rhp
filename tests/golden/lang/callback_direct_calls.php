<?php
class D { public function __construct(public $n){} function __destruct(){ echo "~{$this->n}\n"; } }
function none() { var_dump(func_num_args()); echo json_encode(func_get_args()), "\n"; }
function one($a) { return count(func_get_args()); }
function thrower($a) { throw new Exception('x'); }
class S {
    private static function p($a) { return static::class . $a . func_num_args(); }
    static function run() { return call_user_func([__CLASS__, 'p'], 1, 2) . call_user_func(['S', 'p'], 1) . call_user_func('S::p', 3, 4); }
    function inst() { return call_user_func(['S', 'p'], 1, 2, 3); }
    static function gen() { yield 1; }
}
class T extends S {}
call_user_func('none', 1, 'two', [3]);
var_dump(call_user_func_array('one', [1, 2, 3]));
echo S::run(), T::run(), (new T)->inst(), "\n";
call_user_func('none', new D('a'), new D('b')); echo "after\n";
$r = call_user_func_array('one', [new D('p'), new D('x'), new D('y')]); echo "after $r\n";
try { call_user_func('thrower', 1, new D('t'), 'more'); } catch (Exception $e) { echo $e->getTrace()[0]['function'], count($e->getTrace()[0]['args'] ?? []), "\n"; unset($e); }
$x = 5; $arr = [&$x, &$x]; function setb($a) { $l = func_get_args(); $l[1] = 9; return $a; } call_user_func_array('setb', $arr); var_dump($x);
$a = [1, 2]; array_walk($a, function ($v) { echo func_num_args(), json_encode(func_get_args()), "\n"; });
array_walk($a, 'none', new D('w')); echo "end\n";
foreach (call_user_func('S::gen', 1, 2) as $v) var_dump($v);
echo implode(',', array_map('strtoupper', ['a', 'b'])), "\n";
usort($a, fn($a, $b) => strcmp((string)$b, (string)$a) + array_sum(array_map(fn($x) => 0, [1]))); echo json_encode($a), "\n";
