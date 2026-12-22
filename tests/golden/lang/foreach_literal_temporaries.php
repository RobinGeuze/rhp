<?php
// What a foreach's literal holds goes with the loop.
class D { function __construct(public string $n) {} function __destruct() { echo "destruct {$this->n}\n"; } }
$a = new D('a');
foreach ([[$a]] as $x) { echo "body\n"; }
unset($a, $x);
echo "after 1\n";
$b = new D('b');
foreach (['k' => [[$b], 1]] as $k => [$x, $y]) { echo $k, "\n"; }
unset($b, $x);
echo "after 2\n";
