<?php
// Deprecated methods of internal classes report their use.
ob_start(fn($b) => str_replace(__DIR__ . '/', '', $b));
class Q { private $a = 1; private function m(int $x, array $y, ?callable $z, self $s) { return 3; } }
$m = new ReflectionMethod('Q','m'); $m->setAccessible(true); (new ReflectionProperty('Q','a'))->setAccessible(true);
$p = $m->getParameters(); var_dump($p[0]->isArray(), $p[1]->isArray(), $p[2]->isCallable()); var_dump($p[3]->getClass());
var_dump((new ReflectionFunction('strlen'))->isDisabled());
(new SplFixedArray(1))->__wakeup();
foreach ([new DateTime('2020-01-01 UTC'), new DateTimeImmutable('2020-01-01 UTC'), new DateTimeZone('UTC'), new DateInterval('P1D')] as $o) var_dump($o->__wakeup());
(new DatePeriod(new DateTime('2020-01-01 UTC'), new DateInterval('P1D'), 2))->__wakeup();
set_error_handler(function($n, $m, $f, $l) { echo "H $m $l\n"; });
$m->setAccessible(true); $p[0]->isArray(); call_user_func([$m, 'setAccessible'], false);
set_error_handler(function($n, $m) { throw new Exception($m); });
try { $p[3]->getClass(); } catch (Exception $e) { echo $e; }
