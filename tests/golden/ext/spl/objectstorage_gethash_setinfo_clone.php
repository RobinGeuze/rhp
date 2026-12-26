<?php
// Within an overriding getHash(), setInfo() and cloning a storage that has
// elements are modifications too.
class S extends SplObjectStorage {
    public $cb;
    function getHash($o): string { if ($this->cb) { ($this->cb)(); } return spl_object_id($o) . 'x'; }
}
$x = new SplObjectStorage;
$x[new stdClass] = 1;
$empty = new SplObjectStorage;
$acts = [
    'setInfo' => fn() => $x->setInfo(2),
    'setInfo on empty' => fn() => $empty->setInfo(2),
    'clone' => fn() => clone $x,
    'clone empty' => fn() => clone $empty,
];
foreach ($acts as $name => $act) {
    $s = new S;
    $s->cb = $act;
    try { $s[new stdClass] = 1; echo "$name ok\n"; } catch (Error $e) { echo $name, ': ', $e->getMessage(), "\n"; }
    echo count($s), "\n";
}
$x->rewind();
var_dump($x->getInfo(), count(clone $x));
$x->setInfo(3);
var_dump($x->getInfo());
