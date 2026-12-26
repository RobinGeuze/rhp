<?php
// The refusal comes from the dimension handlers: no offsetSet() frame.
foreach ([fn($o) => $o[5] = 1, function ($o) { unset($o[0]); }, fn($o) => $o->offsetSet(5, 1), fn($o) => $o[] = 1] as $write) {
    $o = new ArrayObject([3, 1, 2]);
    try {
        $o->uasort(function ($a, $b) use ($o, $write) { $write($o); return $a <=> $b; });
    } catch (Error $e) {
        echo $e->getMessage(), "\n";
        foreach ($e->getTrace() as $f) echo '  ', $f['class'] ?? '', $f['type'] ?? '', strstr($f['function'], ':', true) ?: $f['function'], "\n";
    }
}
