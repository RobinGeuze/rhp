<?php
// A name or value in an error text keeps its bytes, UTF-8 or not.
function t($f) { try { var_dump($f()); } catch (Throwable $e) { echo get_class($e), ": ", bin2hex(str_replace(__DIR__, '', $e->getMessage())), "\n"; } }
set_error_handler(function ($no, $msg) { echo "[$no] ", bin2hex($msg), "\n"; return true; });
$b = "a\xff\xc3\xa9\xf4\x8f\xbe\x80";
t(fn() => $b());
t(fn() => new $b);
t(fn() => $b::x());
t(fn() => constant($b));
t(fn() => constant("DateTime::$b"));
t(fn() => (new DateTime)->$b());
t(fn() => DateTime::$b());
t(fn() => (new DateTime)->$b);
t(fn() => $$b);
t(fn() => [][$b]);
t(fn() => array_map($b, [1]));
t(fn() => array_map("$b::x", [1]));
t(fn() => array_map([new DateTime, $b], [1]));
t(fn() => usort($GLOBALS['b'], $b));
t(fn() => strlen(...[$b => 1]));
t(fn() => t(...[$b => 1]));
t(fn() => trigger_error($b));
t(fn() => throw new Exception($b));
t(fn() => (function (int $i) {})($b));
t(fn() => $b + 1);
t(fn() => (new ReflectionClass($b)));
t(fn() => (new ReflectionMethod('DateTime', $b)));
t(fn() => (new ReflectionProperty('DateTime', $b)));
t(fn() => unserialize("O:1:\"\xff\":0:{}") instanceof stdClass);
t(fn() => new DateTime($b));
t(fn() => str_decrement($b));
t(fn() => ini_set($b, 1));
t(fn() => class_implements($b));
eval("class \xff { private \$\xfe; const \xfd = 1; private function \xfc() {} }");
t(fn() => (new ("\xff"))->{"\xfe"});
t(fn() => (new ("\xff"))->{"\xfc"}());
t(fn() => (new ("\xff")) + 1);
t(fn() => (string) (new ("\xff")));
