<?php
// The value a user iterator holds is freed before the iterator, however the loop ends.
ob_start(fn ($out) => str_replace(__DIR__ . '/', '', $out));
class D { function __construct(public $n) {} function __destruct() { echo "d{$this->n} "; } }
class It implements Iterator {
    public $i = 0;
    function __construct(public $n = '') {}
    function current(): mixed { return new D($this->n . $this->i); }
    function key(): mixed { return $this->i; }
    function next(): void { $this->i++; }
    function rewind(): void {}
    function valid(): bool { return $this->i < 2; }
    function __destruct() { echo "it{$this->n} "; }
}
class AI extends ArrayIterator { function current(): mixed { return new D(parent::current()); } function __destruct() { echo 'ai '; } }
function thrown($it) { foreach ($it() as $v) { $v = null; throw new Exception; } }
function caught($it) { try { foreach ($it() as $v) { $v = null; throw new Exception; } } catch (Exception) { echo 'in '; } }
function gen($it) { foreach ($it() as $v) { $v = null; yield 1; } }
function from($it) { yield from $it(); }
function nested($it) { foreach ($it() as $v) { $v = null; foreach (new It('n') as $w) { $w = null; throw new Exception; } } }
foreach ([fn () => new It, fn () => new AI([7, 8])] as $it) {
    foreach (['thrown', 'nested'] as $f) { try { $f($it); } catch (Exception $e) { echo "caught\n"; unset($e); } }
    caught($it); echo "\n";
    $g = gen($it); $g->current(); $g = null; echo "generator\n";
    $g = from($it); $g->current(); $g = null; echo "from\n";
    foreach (from($it) as $v) { $v = null; echo 'body '; } echo "from ends\n";
    foreach ($it() as $v) { $v = null; echo 'body '; } echo "ends\n";
}
// key() comes before the variables are set
class K extends It { function key(): mixed { throw new Exception('k'); } }
$v = 'before';
try { foreach (new K as $k => $v) {} } catch (Exception $e) { echo 'k '; unset($e); }
var_dump($v);
// a reference current() gives is not bound to the variable
class R extends It { public $a = [[1], [2]]; function &current(): mixed { return $this->a[$this->i]; } }
$r = new R;
foreach ($r as $v) { $v[] = 9; }
echo json_encode($r->a), "\n";
// a cycle the iterator holds alone
class C { public $s; function __construct() { $this->s = $this; } function __destruct() { echo 'cycle '; } }
class IC extends It { function current(): mixed { return new C; } }
foreach (new IC as $v) { $v = null; echo gc_collect_cycles(), ' '; }
$v = null;
echo gc_collect_cycles(), "\n";
