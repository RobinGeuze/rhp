<?php
// SplObjectStorage walks its table with a plain position: elements that go
// or come while a loop is at it.
function mk(&$o) {
    $o = [new stdClass, new stdClass, new stdClass, new stdClass];
    $s = new SplObjectStorage;
    foreach ($o as $i => $x) { $s[$x] = $i; }
    return $s;
}
function run($name, $s, $f) {
    echo "$name: ";
    try {
        $n = 0;
        foreach ($s as $i => $x) {
            echo $i, json_encode($s[$x]), ' ';
            $f($i, $x);
            if (++$n > 8) { break; } // (php can go round for ever)
        }
    } catch (Throwable $e) {
        echo get_class($e), ' ', $e->getMessage();
    }
    echo "\n";
    var_dump(count($s), $s->valid(), $s->key());
}
$s = mk($o);
run('the next one', $s, function ($i) use ($s, $o) { if ($i == 0) { $s->offsetUnset($o[1]); } });
$s = mk($o);
run('a later one, and a new one', $s, function ($i) use ($s, $o) {
    if ($i == 0) { $s->offsetUnset($o[2]); $s[new stdClass] = 'new'; }
});
$s = mk($o);
run('the last one', $s, function ($i) use ($s, $o) { if ($i == 2) { $s->offsetUnset($o[3]); } });
$s = mk($o);
$s->rewind(); $s->next(); $s->next();
$s->offsetUnset($o[0]);
var_dump($s->key(), $s->getInfo());

// unset() leaves the position where it is.
$s = mk($o);
run('unset()', $s, function ($i, $x) use ($s) { unset($s[$x]); });
class H extends SplObjectStorage { function getHash($o): string { return 'h' . spl_object_id($o); } }
$h = new H;
$h->addAll(mk($o));
run('unset() with getHash()', $h, function ($i, $x) use ($h, $o) { if ($i == 1) { unset($h[$o[3]]); } });
$s = mk($o);
$s->rewind(); $s->next(); $s->next();
$s->addAll(new SplObjectStorage);
var_dump($s->key(), $s->getInfo());
$s->next();
$s->removeAll(new SplObjectStorage);
var_dump($s->key(), $s->getInfo());
$s->next();
$s->removeAllExcept(mk($p));
var_dump($s->key(), $s->valid(), count($s));
try { unset($s['x']); } catch (TypeError $e) { echo $e->getMessage(), "\n"; }
