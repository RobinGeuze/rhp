<?php
// Recursion php does without the native stack.
$N = 30000;
$a = []; for ($i = 0; $i < $N; $i++) $a = [$a];
unset($a); echo "arrays freed\n";
$e = null; for ($i = 0; $i < $N; $i++) $e = new Exception('x', 0, $e);
$e = null; echo "exceptions freed\n";
$o = null; for ($i = 0; $i < 15000; $i++) { $x = new stdClass; $x->n = $o; $o = $x; }
unset($x); $o = null; echo "objects freed\n";
eval('$x = ' . implode('.', array_fill(0, 12000, '"a"')) . ';'); echo strlen($x), "\n";
eval('$x = ' . implode('+', array_fill(0, 12000, '$i')) . ';'); var_dump($x === 12000 * $i);
$f = tempnam(sys_get_temp_dir(), 'inc');
file_put_contents($f, '<?php if ($d === 2990 && class_exists("Fiber") && Fiber::getCurrent()) { $got = Fiber::suspend("deep"); } if ($d++ < 3000) { include $f; }');
function run($f) { $d = 0; include $f; return [$d, $got ?? null]; }
echo json_encode(run($f)), "\n";
$fb = new Fiber('run'); var_dump($fb->start($f)); echo json_encode(run($f)), "\n"; $fb->resume('back'); echo json_encode($fb->getReturn()), "\n";
$fb = new Fiber('run'); var_dump($fb->start($f)); unset($fb); gc_collect_cycles(); echo "fiber destroyed\n";
$fb = new Fiber('run'); $fb->start($f); try { $fb->throw(new Exception('in')); } catch (Exception $e) { echo $e->getMessage(), ' ', count($e->getTrace()), "\n"; }
unlink($f);
function r($n) { return $n ? array_map('r', [$n - 1]) : 1; }
try { r(1000000); } catch (Error $e) { echo preg_replace('/\d+/', 'N', $e->getMessage()), "\n"; } // the size is the thread's
