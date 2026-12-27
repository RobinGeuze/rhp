<?php
ob_start(fn ($out) => str_replace(__DIR__ . '/', '', $out));
// Arguments of a known function are sent in turn: a by-reference one is
// fetched for writing before the arguments after it run.
function f(&$a, $b = null, &$c = null) { return $b; }
function say($x) { echo "say$x "; return $x; }
class D { public $p = [1]; function __construct(public $n) {} function __destruct() { echo "~$this->n\n"; }
  function kids() { return count($this->p); } function add() { array_push($this->p, $this->kids(), count($this->p)); return $this->p; } }
$i = 1;
try { f($i['a']['b'], say(1)); } catch (Error $e) { echo $e->getMessage(), "\n"; }
try { f($i['a'], new D(1)); } catch (Error $e) { echo $e->getMessage(), "\n"; }
$s = 'str';
try { f($s['a'], say(1)); } catch (Error $e) { echo $e->getMessage(), "\n"; }
try { f($i->p, say(1)); } catch (Error $e) { echo $e->getMessage(), "\n"; }
unset($e);
f($q['x'], var_dump($q)); f($q['y'][], print(count($q) . "\n")); var_dump($q);
f($u, var_dump($u)); f($v, say($v ?? 'null')); echo "\n";
f($w[say('k')], say(2)); echo json_encode($w), "\n";
f($w['k'], $w = 5); var_dump($w);
$g = [1, 2]; f($g[0], $g = [3]); echo json_encode($g), "\n";
$z = 1; $y = 2; f($z, $z = &$y); $z = 9; echo $y, "\n";
f($m['a'], f($m['b'], say(3)), $m['c']); echo json_encode($m), "\n";
$o = new D('o'); echo json_encode($o->add()), "\n"; f($o->new[1], count((array) $o)); echo json_encode($o), "\n";
$l = [3, 1]; array_push($l, count($l), array_pop($l)); echo json_encode($l), "\n";
