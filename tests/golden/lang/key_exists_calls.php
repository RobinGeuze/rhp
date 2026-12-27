<?php
// array_key_exists() called with every kind of argument, more than once from
// the same place.
namespace App {
    function has($k, $a)
    {
        return array_key_exists($k, $a);
    }
}

namespace {
    set_error_handler(function ($no, $msg) {
        echo "[$no: $msg]\n";
        return true;
    });
    class D
    {
        public function __destruct()
        {
            echo "gone\n";
        }
    }
    $r = 'ref';
    $a = ['a' => 1, 'null' => null, 5 => 'five', '' => 'empty', 'r' => &$r, 1 => 0];
    foreach (['a', 'null', 'none', 5, '5', '05', 6, '', 'r', null, 1.5, 1.0, true, false, [], new D] as $k) {
        for ($i = 0; $i < 2; $i++) {
            foreach (['array_key_exists', 'App\has', 'key_exists'] as $f) {
                try {
                    var_dump($f == 'App\has' ? App\has($k, $a) : ($f == 'key_exists' ? key_exists($k, $a) : array_key_exists($k, $a)));
                } catch (TypeError $e) {
                    echo $e->getMessage(), "\n";
                }
            }
        }
    }
    unset($k);
    foreach ([null, 'str', 5, new ArrayObject(['a' => 1])] as $no) {
        for ($i = 0; $i < 2; $i++) {
            try {
                var_dump(array_key_exists('a', $no));
            } catch (TypeError $e) {
                echo $e->getMessage(), "\n";
            }
        }
    }
    $ref = &$a;
    $key = 'a';
    $kr = &$key;
    for ($i = 0; $i < 2; $i++) {
        // The array goes with the call, and what it holds.
        var_dump(array_key_exists($i, [new D]));
        echo "-\n";
        var_dump(array_key_exists("x$i", ['x1' => new D]));
        var_dump(array_key_exists($kr, $ref), array_key_exists(array: $a, key: 'a'));
        try {
            array_key_exists('a');
        } catch (ArgumentCountError $e) {
            echo $e->getMessage(), "\n";
        }
        array_key_exists('a', $a);
    }
    var_dump(array_map('array_key_exists', ['a', 'q'], [$a, $a]));
    echo "end\n";
}
