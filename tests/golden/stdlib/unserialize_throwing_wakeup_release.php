<?php
// An object whose delayed __wakeup()/__unserialize() threw is never
// destructed, also while something else still holds it.
class K { public $n; function __destruct() { echo "~K{$this->n}\n"; } }
class T {
    public $k;
    static $keep;
    function __wakeup() { if (self::$keep) self::$keep = $this; throw new Exception('no'); }
    function __destruct() { echo "~T\n"; }
}
class U {
    public $k;
    function __unserialize(array $d): void { $this->k = $d['k']; throw new Exception('un'); }
    function __destruct() { echo "~U\n"; }
}
$k = fn($n) => 'O:1:"K":1:{s:1:"n";i:' . $n . ';}';
$cases = [
    'O:1:"T":0:{}',
    'O:1:"T":1:{s:1:"k";' . $k(1) . '}',
    'O:1:"T":1:{s:1:"k";R:1;}',
    'a:3:{i:0;' . $k(2) . 'i:1;O:1:"T":1:{s:1:"k";' . $k(3) . '}i:2;O:1:"T":0:{}}',
    'a:2:{i:0;O:1:"T":0:{}i:0;' . $k(4) . '}',
    'O:1:"U":1:{s:1:"k";' . $k(5) . '}',
    'a:2:{i:0;O:1:"U":1:{s:1:"k";' . $k(6) . '}i:1;b:9;}',
];
foreach ([false, true] as $keep) {
    foreach ($cases as $s) {
        T::$keep = $keep;
        echo '-- ', $s, "\n";
        try {
            var_dump(@unserialize($s));
        } catch (Exception $e) {
            echo 'caught ', $e->getMessage(), "\n";
        }
        unset($e);
        echo "drop\n";
        T::$keep = null;
    }
}
gc_collect_cycles();
$x = new K; $x->n = 'last'; unset($x);
