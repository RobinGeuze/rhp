<?php
// What __get() returns for an unset typed property is checked in `??` and
// below isset() and empty(); empty() of the property itself does not check.
ob_start(fn ($out) => str_replace(__DIR__ . '/', '', $out)); // no checkout path in the output
class M {
    public ?M $o;
    public int $i;
    public $u;
    function __construct(public mixed $give) { unset($this->o, $this->i, $this->u); }
    function __isset($n) { return true; }
    function __get($n) { return $this->give; }
}
foreach (['str', '12', null, 5, new M(1)] as $give) {
    foreach (['o', 'i', 'u', 'none'] as $p) {
        $m = new M($give);
        foreach ([
            fn() => $m->$p ?? 'def', fn() => empty($m->$p), fn() => isset($m->$p), fn() => $m->$p['x'] ?? 'dd',
            fn() => empty($m->$p['x']), fn() => isset($m->$p->x), fn() => $m?->$p ?? 'k',
        ] as $i => $f) {
            try {
                $r = $f();
                echo "$p $i: ", is_object($r) ? $r::class : json_encode($r), "\n";
            } catch (TypeError $e) {
                echo "$p $i: ", $e->getMessage(), "\n";
            }
        }
    }
}
