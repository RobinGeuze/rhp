<?php
// A list lets go of its elements from the tail to the head, wherever they
// were put in.
class D { function __construct(public $n) {} function __destruct() { echo $this->n, ' '; } }
function fill($l) {
    for ($i = 0; $i < 4; $i++) { $l->push(new D($i)); }
    $l->unshift(new D('a'));
    $l->add(2, new D('m'));
    $l->unshift(new D('b'));
    return $l;
}
$l = fill(new SplDoublyLinkedList);
$l = null;
echo "\n";
$l = fill(new SplQueue);
unset($l[3], $l[0]);
echo '| ';
$l[1] = new D('new');
echo '| ';
$l = null;
echo "\n";
$l = fill(new class extends SplStack { public $own; });
$l->own = new D('own');
$kept = $l->bottom();
$l = null;
echo "\n";
$l = new class extends SplQueue { public $own; };
$l->own = new D('own'); $l[] = new D(1); $l[] = new D(2);
$l = null;
echo "\n";
$o = new D('next');
var_dump(spl_object_id($o));
(function () { fill(new SplStack)->pop(); })();
echo "\n";
$l = new SplDoublyLinkedList;
$l->push(new D('last')); $l->push(new D('gone')); $l->pop();
$l->push(new D('later'));
$l = null;
echo "\n";
