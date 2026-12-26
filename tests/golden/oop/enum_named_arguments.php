<?php
enum Su: string { case A = 'a'; case B = 'b'; }
function t($l, $f) { echo $l, ': '; try { var_dump($f()); } catch (Throwable $e) { echo get_class($e), ': ', $e->getMessage(), "\n"; } }
t('cufa string', fn() => call_user_func_array("Su::from", ["value" => "b"]));
t('cufa array', fn() => call_user_func_array([Su::A, "tryFrom"], ["value" => "zz"]));
t('cuf', fn() => call_user_func("Su::from", value: "a"));
t('first class', fn() => (Su::from(...))(value: "a"));
t('array call', function () { $c = ["Su", "from"]; return $c(value: "b"); });
t('string call', function () { $c = "Su::tryFrom"; return $c(...["value" => "b"]); });
t('closure unpack', function () { $c = Su::from(...); return $c(...["value" => "b"]); });
t('fromCallable', fn() => Closure::fromCallable("Su::from")(value: "b"));
t('cufa closure', fn() => call_user_func_array(Su::from(...), ["value" => "b"]));
t('unknown', fn() => call_user_func_array("Su::from", ["valu" => "b"]));
t('cases', fn() => call_user_func_array("Su::cases", ["x" => 1]));
t('twice', fn() => call_user_func_array("Su::from", ["b", "value" => "b"]));
t('no case', fn() => call_user_func("Su::from", value: "q"));
t('fiber', function () { $f = new Fiber(Su::from(...)); $f->start(value: "a"); return $f->getReturn(); });
t('iterator_apply', fn() => iterator_apply(new ArrayIterator([1]), Su::from(...), ["value" => "a"]));
t('reflection', fn() => (new ReflectionMethod('Su', 'from'))->invoke(null, value: "a"));
t('callback named', fn() => call_user_func(callback: "strlen", string: "abc"));
t('callback named, enum', fn() => call_user_func(callback: "Su::from", value: "a"));
t('callback named, user', fn() => call_user_func(callback: fn(...$a) => $a, x: 1, y: 2));
t('callback only', fn() => call_user_func(callback: "time") > 0);
t('no callback', fn() => call_user_func(string: "abc"));
t('through a value', function () { $f = 'call_user_func'; return $f(callback: "strlen", string: "abc"); });
