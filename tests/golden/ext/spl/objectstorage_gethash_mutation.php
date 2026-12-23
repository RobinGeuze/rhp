<?php
// While an overriding getHash() runs, no storage may change.
class S extends SplObjectStorage {
    public $f = null;
    public function getHash($o): string { if ($f = $this->f) { $this->f = null; $f($o); } return spl_object_id($o) . 'h'; }
}
$plain = new SplObjectStorage;
$plain[$p = new stdClass] = 'p';
$multi = new MultipleIterator;
$ops = [
    'set' => function ($o) use ($plain) { $plain[$o] = 1; },
    'unset' => function ($o) use ($plain) { unset($plain[$o]); },
    'attach other' => function ($o) use ($multi) { $multi->attachIterator(new ArrayIterator([])); },
    'read' => function ($o) use ($plain) { var_dump(isset($plain[$o]), count($plain)); },
    'throw' => function ($o) { throw new Exception('from getHash'); },
];
foreach ($ops as $n => $f) {
    foreach (['offsetSet', 'offsetExists', 'offsetUnset'] as $m) {
        $s = new S; $s->f = $f;
        try { var_dump($s->$m($p)); } catch (Throwable $e) { echo "$n $m: ", get_class($e), ': ', $e->getMessage(), "\n"; }
        var_dump(count($s));
    }
}
foreach (['addAll', 'removeAll', 'removeAllExcept'] as $m) {
    $s = new S;
    $s[$p] = 1; $s[new stdClass] = 2;
    $s->f = function () use ($plain, $p) { unset($plain[$p]); };
    try { var_dump($s->$m($plain)); } catch (Error $e) { echo "$m: ", $e->getMessage(), "\n"; }
    var_dump(count($s), count($plain));
}
// getHash() is done: changes work again.
unset($plain[$p]);
var_dump(count($plain));
foreach (['current', 'key'] as $m) {
    try { $multi->$m(); } catch (RuntimeException $e) { echo $e->getMessage(), "\n"; }
}
