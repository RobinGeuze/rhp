<?php
// The arguments of a builtin go when it returns, in their order: the
// destructors of what only they held run before the result is used.
class D { function __construct(public $n) {} function __destruct() { echo "~{$this->n} "; } function __toString() { return "s{$this->n}"; } }
class C extends D implements Countable { function count(): int { echo "count "; return 3; } }
class W extends D { function __destruct() { echo "~{$this->n} "; throw new Exception("dtor {$this->n}"); } }
function say($x) { echo json_encode($x), "\n"; return $x; }
$keep = new D('keep');
function f() {
    say(is_object(new D(1)));
    say(is_array([new D(2), new D(3)]));
    say(count([new D(4), new D(5)]));
    say(count(new C(6)));
    say(is_null(new D(7)) ? 'y' : 'n');
    say(strlen(new D(8)));
    say(in_array('s', [new D(9)]));
    say(str_replace(new D(10), 'x', new D(11)));
    say(array_keys(['a' => new D(12)]));
    $v = [new D(13)]; say(count($v)); $v = null; echo "gone\n";
    $a = [new D(14)]; $b = $a; $a = 1; say(is_array($b)); $b = 2; echo "gone\n";
    say(array_map(function ($o) { echo "cb{$o->n} "; return $o->n; }, [new D(15), new D(16)]));
    // What the builtin returns keeps it.
    $r = array_values([new D(17)]); echo "kept\n"; $r = null; echo "gone\n";
    $r = array_filter([new D(18), new D(19)], fn($o) => $o->n == 19); echo "kept\n"; unset($r); echo "gone\n";
    // An error: the exception's trace keeps the arguments.
    try { array_chunk([new D(20)], 0); } catch (ValueError $e) { echo $e->getMessage(), "\n"; unset($e); echo "gone\n"; }
    try { count(new D(21)); } catch (TypeError $e) { echo $e->getMessage(), "\n"; unset($e); echo "gone\n"; }
    try { strlen([new D(22)]); } catch (TypeError $e) { echo $e->getMessage(), "\n"; unset($e); echo "gone\n"; }
    try { array_map(fn($o) => throw new Exception('cb'), [new D(23)]); } catch (Exception $e) { echo $e->getMessage(), "\n"; unset($e); echo "gone\n"; }
    try { say(count([new W(24)])); echo "not reached\n"; } catch (Exception $e) { echo $e->getMessage(), "\n"; }
    try { say(array_keys([new W(25), new D(26)])); echo "not reached\n"; } catch (Exception $e) { echo $e->getMessage(), "\n"; }
    $r = [new D(27)]; $s = &$r; say(count($s)); unset($s); $r = 0; echo "gone\n";
    echo count([new D(28)]) + count([new D(29)]), "\n";
}
f();
// A loop's call site, with and without something to destruct.
foreach ([[1], [new D(30)], [new D(31), 2], 'x' => [3]] as $k => $a) { $n = count($a); unset($a); echo $n, ' '; }
echo "\nend\n";
