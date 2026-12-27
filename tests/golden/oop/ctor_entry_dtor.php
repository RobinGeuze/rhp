<?php
// A constructor that throws, or cannot be entered, leaves no destructor to
// run: the second object of the same `new` as well as the first, and the
// objects made around it keep theirs.
class D {
    public function __construct(public string $n, bool $fail = false, private ?D $inner = null) {
        echo "ctor $n\n";
        if ($fail) {
            throw new RuntimeException("no $n");
        }
    }
    public function __destruct() { echo "dtor $this->n\n"; }
}
class Typed {
    public function __construct(int $x) { echo "typed $x\n"; }
    public function __destruct() { echo "dtor typed\n"; }
}
class Plain {
    public $log = [];
    public function __construct() { $this->log[] = 'made'; }
    public function __destruct() { echo "dtor plain ", count($this->log), "\n"; }
}
function make(string $n, bool $fail) {
    try {
        $d = new D($n, $fail);
        echo "made $d->n\n";
    } catch (RuntimeException $e) {
        echo get_class($e), ': ', $e->getMessage(), ' at ', $e->getTrace()[0]['class'], $e->getTrace()[0]['type'], $e->getTrace()[0]['function'], "\n";
    }
    echo "left $n\n";
}
foreach (['a', 'b', 'c', 'd', 'e'] as $i => $n) {
    make($n, $i == 1 || $i == 2 || $i == 4);
}
function typed($v) {
    try {
        $t = new Typed($v);
    } catch (TypeError $e) {
        echo preg_replace('/, called.*/', '', $e->getMessage()), "\n";
    }
}
foreach ([1, 'x', 2, [], '3'] as $v) {
    typed($v);
}
function few(bool $none) {
    try {
        $none ? new Typed() : new Typed(5);
    } catch (ArgumentCountError $e) {
        echo preg_replace('/, 0 passed.*/', '', $e->getMessage()), "\n";
    }
}
few(false); few(true); few(true); few(false);
// The argument itself throws, or is an object with a destructor.
function nested(bool $f1, bool $f2) {
    try {
        $x = new D('outer', $f1, new D('inner', $f2));
        echo "both\n";
    } catch (RuntimeException $e) {
        echo $e->getMessage(), "\n";
        unset($e);
    }
    echo "end nested\n";
}
nested(false, false); nested(true, false); nested(false, true); nested(true, true); nested(false, false);
// The result is not used; a constructor that makes objects of its class.
for ($i = 0; $i < 3; $i++) {
    new Plain;
    echo "after plain $i\n";
}
class Tree {
    private $kids = [];
    function __construct(private int $d) {
        for ($i = 0; $i < $d; $i++) {
            $this->kids[] = new Tree($d - 1);
        }
        if ($d == 0) return;
    }
    function __destruct() { echo $this->d; }
}
new Tree(3);
echo "\n";
// exit in a constructor, last.
class Quits { function __construct($q) { if ($q) { echo "quit\n"; exit; } } function __destruct() { echo "dtor quits\n"; } }
foreach ([0, 1] as $q) { $k[] = new Quits($q); }
