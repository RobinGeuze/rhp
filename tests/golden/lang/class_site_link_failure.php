<?php
// A class whose linking fails gives its number to the next class: sites
// that met classes before must not take the new one for another.
ob_start(fn ($out) => str_replace(__DIR__ . '/', '', $out));
spl_autoload_register(function ($c) { echo "[load $c]"; if ($c === 'NoSuch') throw new Exception("no $c"); });
class One { public $p = 'One::p'; const K = 'One::K'; public static $s = 'One::s'; }
function prop($o) { return $o->p; }
function put($o) { $o->p = 'put'; $o->p .= '!'; return $o->p; }
function kind($o) { return [$o instanceof One, $o instanceof Two, $o instanceof Three]; }
echo prop(new One), put(new One), json_encode(kind(new One)), "\n";
for ($i = 0; $i < 3; $i++) {
    try { eval("class Bad$i extends NoSuch { public \$z; public \$p; }"); } catch (Exception $e) { echo $e->getMessage(), "\n"; }
    if ($i == 0) { eval('class Two { public $x = "Two::x"; public $p = "Two::p"; const K = "Two::K"; public static $s = "Two::s"; }'); }
    if ($i == 1) { eval('class Three extends Two { public $p = 3; const K = "Three::K"; }'); }
    foreach (['One', 'Two', 'Three'] as $c) {
        if (!class_exists($c, false)) continue;
        $o = new $c;
        echo $c, ' ', prop($o), ' ', put($o), ' ', json_encode(kind($o)), ' ', $c::K, ' ', $c::$s, "\n";
    }
}
echo Two::K, Three::K, Two::$s, Three::$s, get_class(new Two), get_class(new Three), "\n";
