<?php
// The links of an element that became the end of its list, and what a clone
// and the end of the script see.
function show($l) {
    $a = [];
    foreach ($l as $k => $v) { $a[] = "$k=>$v"; }
    echo count($l), ': ', implode(' ', $a), ' ', json_encode($l->__serialize()[1]), "\n";
}
$l = new SplDoublyLinkedList;
$l->push('a'); $l->unshift('b'); $l->pop(); $l->push('c'); $l->push('d');
show($l);
echo $l->offsetGet(2), "\n";
$l->unshift('e'); $l->unshift('f'); $l->shift(); $l->pop(); $l->pop(); $l->push('g');
show($l);

mt_srand(3);
foreach (['SplDoublyLinkedList', 'SplQueue', 'SplStack'] as $c) {
    $l = new $c;
    $model = [];
    for ($i = 0; $i < 3000; $i++) {
        $n = count($model);
        $at = mt_rand(0, 2);
        switch (mt_rand(0, 7)) {
            case 0: case 1: case 2: $l->push($i); $model[] = $i; break;
            case 3: $l->unshift($i); array_unshift($model, $i); break;
            case 4: if ($n) { $l->pop(); array_pop($model); } break;
            case 5: if ($n) { $l->shift(); array_shift($model); } break;
            case 6: if ($n > $at) { unset($l[$at]); array_splice($model, $c === 'SplStack' ? $n - 1 - $at : $at, 1); } break;
            case 7: if ($n > 9) { $l = clone $l; } break;
        }
        if ($l->__serialize()[1] !== $model) { echo "$c differs at $i\n"; break; }
    }
    echo $c, ' ', count($l), "\n";
}

foreach (['SplDoublyLinkedList', 'SplStack'] as $c) {
    $l = new $c;
    foreach ([1, 2, 3] as $i) { $l->push($i); }
    $l->rewind();
    $l->next();
    $k = clone $l;
    echo $l->current(), '@', $l->key(), ' clone ', $k->current(), '@', $k->key(), "\n";
}
$s = new SplObjectStorage;
$s[new stdClass] = 'one'; $s[new ArrayObject] = 'two';
$s->rewind();
$s->next();
$k = clone $s;
echo $s->key(), $s->getInfo(), ' clone ', $k->key(), $k->getInfo(), "\n";

class D {
    function __construct(public $n) {}
    function __destruct() { echo "~$this->n "; }
}
$last = new SplDoublyLinkedList;
foreach ([1, 2, 3] as $i) { $last->push(new D($i)); }
echo "end\n";
