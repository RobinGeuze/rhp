<?php
// An object that zend_parse_parameters makes a string is released right there,
// before the next argument is parsed and before the function runs.
ob_start(fn ($out) => str_replace(__DIR__ . "/", "", $out));
class D { public function __construct(public $n='d'){} function __toString(){ echo "ts{$this->n} "; return 'D'; } function __destruct(){ echo "~{$this->n}\n"; } }
echo "is_a\n"; var_dump(is_a(new D('a'), new D('b')));
class A { function __construct(public $n){} function __toString(){ return "abc"; } function __destruct(){ echo "~A{$this->n}\n"; } }
var_dump(strlen(new A(1)));
var_dump(str_replace(new A(1), new A(2), "abc"));
var_dump(str_contains(new A(1), new A(2)));
var_dump(implode(new A(3), [new A(4), new A(5)]));
var_dump(in_array("abc", [new A(6)]));
var_dump(trim(new A(7), new A(8)));
var_dump(method_exists(new A(9), new A(10)));
var_dump(property_exists(new A(9), new A(10)));
var_dump(is_subclass_of(new A(9), new A(10)));
class B { function __construct(public $n, public $s='/b/'){} function __toString(){ echo "ts{$this->n} "; return $this->s; } function __destruct(){ echo "~B{$this->n}\n"; } }
echo preg_replace_callback(new B(1), function($m){ echo "cb\n"; return 'x'; }, new B(2,'abc')), "\n";
$a = new B(3); $b = 'x';
var_dump(is_a($a, new B(4)));
var_dump(property_exists(new B(5), new B(6)));
call_user_func('is_a', new B(7), new B(8));
call_user_func_array('is_a', [new B(7), new B(8)]);
array_map('is_a', [new B(9)], [new B(10)]);
$f='is_a'; $f(new B(11), new B(12));
is_a(...[new B(13), new B(14)]);
is_a(class: new B(15), object_or_class: new B(16));
$c = is_a(...); $c(new B(17), new B(18));
var_dump(str_repeat(new B(19), 2) . strtoupper(new B(20)));
var_dump(get_class(new B(21)), iterator_apply(new ArrayIterator([1]), fn() => print("x\n"), [new B(22)]));
define(new B(23, 'KK'), new B(24)); echo "defined\n";
var_dump(max(new B(25), new B(26)) instanceof B);
echo str_pad(new B(27), 6, new B(28)), "\n";
setlocale(0, new B(29,'C'));
var_dump(array_key_exists("a", ["a"=>new B(30)]));
(new ArrayObject([]))->offsetSet(new B(31)."", new B(32));
$o = new DateTime(new B(33, '2020-01-01')); echo "dt\n";
$o->modify(new B(34, '+1 day')); echo $o->format(new B(35, 'Y')), "\n";
new Exception(new B(36)); echo "ex\n";
sprintf(new B(37, '%s'), new B(38)); 
class C { function __construct(public $n, public $s='b'){} function __toString(){ echo "ts{$this->n} "; debug_print_backtrace(); return $this->s; } function __destruct(){ echo "~C{$this->n}\n"; if ($this->n=='t') throw new Exception('dtor'); } }
class Q { public $o; function __toString(){ return 'q'; } function __destruct(){ echo "~Q\n"; } }
str_replace(new C(1), "x", new C(2));
try { var_dump(str_pad(new C('t'), "5", new C(3))); } catch (Exception $e) { echo $e->getMessage(), "\n"; }
unset($e);
try { str_pad(new C(4), new C(5), new C(6)); } catch (TypeError $e) { echo $e->getMessage(), "\n", "\n"; }
unset($e);
function mk() { $q = new Q; $q->o = new C(7); return $q; }
var_dump(is_subclass_of(new C(8), mk()));
$k = new C(9); var_dump(str_contains($k, $k)); unset($k);
var_dump(ucwords(new C(10, 'a b'), new C(11, ' ')));
var_dump(explode(new C(12,','), new C(13,'a,b'), "1"));
var_dump(number_format("12", "1", new C(14,','), new C(15, '.')));
var_dump(str_starts_with(new C(16), new C(17)));
$f = 'trim'; $f(new C(19), new C(20));
var_dump(array_map('trim', [new C(21), new C(22)]));
