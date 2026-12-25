<?php
// Values that move between temporaries: what the move releases is
// destructed before the next instruction, at its line, inside its try.
class D { function __construct(public $n) {} function __destruct() { echo "~{$this->n} "; } }
function mk($n) { return new D($n); }
function thrower($n) { return new class($n) { function __construct(public $n) {} function __destruct() { echo "~t{$this->n} "; throw new Exception("from {$this->n}"); } }; }
function f($c) {
    $x = $c ? mk('a') : null; echo '1 ';
    $x = $c ? mk('b') : mk('c'); echo '2 ';
    $c ? mk('d') : null; echo '3 ';
    $y = mk('e') ?: mk('f'); echo '4 ';
    $y = null ?? mk('g'); echo '5 ';
    $z = [$c ? mk('h') : 0, $c ? [mk('i')] : 0]; echo '6 ';
    $z = $c ? $z[0] : 1; echo '7 ';
    $z = match (true) { $c => mk('j'), default => mk('k') }; echo '8 ';
    $z = $c ? 'str' : mk('l'); echo '9 ';
    ($c ? mk('m') : mk('n'))->n; echo '10 ';
    $q = ($c ? mk('o') : mk('p'))->n . ($c ? mk('q') : mk('r'))->n; echo $q, ' 11 ';
    for ($i = 0; $i < 3; $i++) { $w = $i ? ($i == 1 ? mk("s$i") : "t$i") : [mk("u$i")]; echo "($i) "; }
    try { $c ? thrower('v') : 0; echo 'not here'; } catch (Exception $e) { echo $e->getMessage(), ' '; }
    try {
        $w = $c ? thrower('w') : 0;
        $w = $c ? 1 : 0;
        echo 'not here';
    } catch (Exception $e) { echo $e->getMessage(), ' line ', $e->getLine() - __LINE__, ' '; }
    echo "end\n";
}
f(true); echo "\n"; f(false); echo "\n"; f(1);
// Properties that drop objects, at instructions that dropped plain values.
class H { public $v = 1; public ?D $d = null; public array $l = []; }
function put($h, $v) { $h->v = $v; echo '. '; }
function putd($h, $v) { $h->d = $v; echo ', '; }
$h = new H;
foreach ([2, mk('A'), 'x', [mk('B')], mk('C'), null, [1], mk('D'), 3] as $v) { put($h, $v); unset($v); echo '; '; }
foreach ([null, mk('E'), mk('F'), null] as $v) { putd($h, $v); unset($v); echo '; '; }
put($h, mk('G')); put($h, mk('I')); $h->v = mk('J'); $h->v = 1; echo "\n";
$o = new H; $o->v = new H; $o->v->v = mk('K');
echo $o->v->v->n, ' '; $o->v = 5; echo $o->v, ' '; echo mk('L')->n, ' '; $n = mk('M')->n; echo "done\n";
