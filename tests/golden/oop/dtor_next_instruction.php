<?php
// A destructor runs before the next instruction, whatever kind that is: a
// jump, an int operation, an echo, the end of a try.
class E1 extends Exception {}
class D
{
    public static int $locked = 0;
    public function __construct(public string $n, public bool $throw = false) { self::$locked++; }
    public function __destruct()
    {
        self::$locked--;
        echo "[$this->n]";
        if ($this->throw) { throw new E1($this->n); }
    }
}
class P { public $p; public $q; public ?D $t = null; }

function props(): void
{
    $o = new P;
    $o->p = new D('echo'); $o->p = null; echo "after\n";
    $o->p = new D('static'); $o->p = null; $x = D::$locked; echo " $x\n";
    $o->p = new D('jump'); $i = 0;
    while ($i < 3) { $o->p = $i; $i++; if ($i === 1) { echo " first"; } }
    echo "\n";
    $o->t = new D('typed'); $o->t = null; $i = 1; $i = $i + 1; echo " $i\n";
    $o->t = new D('typed 1'); $o->t = new D('typed 2'); echo " replaced\n"; $o->t = null; echo "\n";
}

function thrown(): string
{
    $o = new P;
    $o->q = new D('thrower', true);
    try { $o->q = null; } catch (E1 $e) { return 'caught ' . $e->getMessage() . ' at ' . $e->getLine(); }
    return 'escaped';
}

function in_finally(): void
{
    $o = new P;
    $o->q = new D('in try', true);
    try { try { $o->q = 1; } finally { echo ' finally'; } } catch (E1) { echo " caught\n"; }
}

for ($i = 0; $i < 2; $i++) {
    props();
    echo thrown(), "\n";
    in_finally();
}

// By name, by a computed name, in an array, a static property.
$o = new P;
$o->p = new D('dyn'); $n = 'p'; $o->$n = 0; echo " dyn\n";
$o->p = [new D('elem')]; $o->p[0] = 0; echo " elem\n";
$o->p = [new D('elem unset')]; unset($o->p[0]); echo " unset\n";

// The key of an element write whose read warns.
set_error_handler(function ($no, $msg) { $GLOBALS['held'] = null; echo "<$msg>"; return true; });
$held = new D('held');
(function () { $a = []; $a[$undef] = 1; echo ' ', count($a), "\n"; })();
restore_error_handler();

$o->p = new class { public function __destruct() { echo "[exit]"; exit; } };
$o->p = null;
echo "not reached\n";
