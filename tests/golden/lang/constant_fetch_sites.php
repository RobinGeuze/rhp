<?php
// What a constant fetch keeps from one run of it to the next.
namespace App {
    set_error_handler(function ($n, $m) { echo "[$m]\n"; });
    function size() { return PHP_INT_SIZE; }
    function mine() { return MINE; }
    function twice() { foreach ([1, 2] as $i) { yield LATE; } }

    echo size(), "\n";
    // php's opcode has the global one by now.
    define('App\PHP_INT_SIZE', 'own');
    echo size(), ' ', \App\PHP_INT_SIZE, "\n";

    // An undefined one is looked up again.
    for ($i = 0; $i < 3; $i++) {
        try {
            echo mine(), "\n";
        } catch (\Error $e) {
            echo $e->getMessage(), "\n";
            if ($i == 0) { define('MINE', [1, 'a' => 'b']); }
            else { define('App\MINE', 'namespaced'); }
        }
    }
    define('App\MINE', 'too late');
    echo json_encode(mine()), ' ', MINE, "\n";

    // The value fetched is a copy.
    function change() { $a = LISTED; $a[] = 2; return count($a) + count(LISTED); }
    const LISTED = [1];
    echo change(), change(), "\n";

    // A deprecated one says so each time.
    #[\Deprecated('use another')]
    const OLD = 5;
    function old() { return OLD; }
    for ($i = 0; $i < 2; $i++) { echo old(), "\n"; }
    for ($i = 0; $i < 2; $i++) { echo \E_STRICT, "\n"; }

    // An object, whose last handle is the constant's.
    class Told { public function __destruct() { echo "gone\n"; } }
    define('TOLD', new Told);
    function told() { return TOLD; }
    for ($i = 0; $i < 2; $i++) { echo get_class(told()), "\n"; }
    foreach (['a', 'b'] as $v) { eval("echo PHP_VERSION_ID > 80000 ? '$v' : '', \"\n\";"); }
    echo "end\n";
}
