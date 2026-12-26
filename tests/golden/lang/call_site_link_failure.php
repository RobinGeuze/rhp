<?php
// A class that cannot be linked yet gives its place up; the class that takes
// it later is another one, and a call site or a type that met one of them
// must not mistake it for the other.
spl_autoload_register(function ($n) {
    echo "[load $n]\n";
    if ($n === 'Mid') { probe(new Known); eval('class Mid extends Known { function id() { return "mid"; } private function own() { return "mid own"; } }'); probe(new Mid); }
    if ($n === 'Ret') { probe(new Known); eval('class Ret extends Known { function id() { return "ret"; } }'); probe(new Ret); }
    if ($n === 'Bad') { eval('class Filler { function id() { return "filler"; } } '); probeAll(new Filler); }
});
class Known { function id() { return 'known'; } function mk(): Known { return $this; } private function own() { return 'known own'; } function callOwn() { return $this->own(); } }
function probe($o) { echo $o->id(), ' ', $o instanceof Known ? $o->callOwn() : '-', ' ', takes($o), "\n"; }
function takes(Known|Stringable $k) { return get_class($k); }
function probeAll(...$os) { foreach ($os as $o) { try { probe($o); } catch (TypeError $e) { echo preg_replace('/, called.*/', '', $e->getMessage()), "\n"; } } }
probe(new Known);
class Late extends Mid { function id() { return 'late'; } function mk(): Ret { return new Ret; } }
probeAll(new Late, new Mid, new Known, (new Late)->mk());
try { eval('class Broken extends Bad { function id() { return "broken"; } }'); } catch (Error $e) { echo $e->getMessage(), "\n"; }
eval('class After { function id() { return "after"; } function callOwn() { return "after own"; } }');
eval('class After2 extends Known { function id() { return "after2"; } }');
probeAll(new After2, new Known, new Late);
try { probe(new After); } catch (TypeError $e) { echo preg_replace('/, called.*/', '', $e->getMessage()), "\n"; }
