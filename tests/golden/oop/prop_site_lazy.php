<?php
// Lazy objects at instructions that have served ordinary ones.
class L {
    public $a = 'a'; public int $n = 1; public array $l = [];
    function __construct() { echo '[ctor]'; $this->a = 'made'; $this->n = 2; }
}
function rd($o) { return $o->a; }
function wr($o, $v) { $o->a = $v; }
function wn($o, $v) { $o->n = $v; }
function add($o) { $o->l[] = 1; $o->n++; return count($o->l); }
function isn($o) { return $o->a ?? 'null'; }
$r = new ReflectionClass(L::class);
$ghost = fn () => $r->newLazyGhost(function ($o) { echo '[init ghost]'; $o->__construct(); });
$proxy = fn () => $r->newLazyProxy(function () { echo '[init proxy]'; return new L; });
$warm = new L;
for ($i = 0; $i < 2; $i++) {
    foreach (['ghost', 'proxy'] as $kind) {
        echo "\n$kind\n";
        rd($warm); wr($warm, 1); wn($warm, 1); add($warm); isn($warm);
        $o = $$kind(); echo rd($o), rd($o), "\n";
        $o = $$kind(); wr($o, 'w'); echo rd($o), "\n";
        $o = $$kind(); wn($o, 5); echo $o->n, "\n";
        $o = $$kind(); echo add($o), add($o), $o->n, "\n";
        $o = $$kind(); echo isn($o), "\n";
        $o = $$kind(); $r->getProperty('a')->setRawValueWithoutLazyInitialization($o, 'raw');
        echo rd($o), '|'; wr($o, 'raw2'); echo rd($o), '|'; var_dump($r->isUninitializedLazyObject($o));
        echo $o->n, rd($o), "\n";
        $o = $$kind(); $r->getProperty('a')->skipLazyInitialization($o);
        echo rd($o), '|'; wr($o, 'skipped'); echo rd($o), "\n";
        $o = new L; $r->resetAsLazyGhost($o, function ($o) { echo '[reset]'; $o->a = 'again'; });
        echo rd($o), $o->n, "\n";
        $bad = $r->newLazyGhost(function ($o) { $o->a = 'half'; throw new Exception('init failed'); });
        foreach ([1, 2] as $_) { try { echo rd($bad); } catch (Exception $e) { echo $e->getMessage(), "\n"; } }
        try { wr($bad, 'x'); } catch (Exception $e) { echo $e->getMessage(), "\n"; }
    }
}
