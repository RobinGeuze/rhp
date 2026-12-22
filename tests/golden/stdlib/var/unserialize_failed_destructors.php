<?php
// A failed unserialize() destroys what it parsed before it returns.
class T { public function __unserialize(array $data): void { echo "never\n"; } }
class P { public $a; }
class D { public function __destruct() { echo "destroyed\n"; } }
foreach ([
    'O:1:"D":0:{',
    'a:1:{i:0;O:1:"D":0:{}',
    'a:2:{i:0;O:1:"D":0:{}X',
    'O:1:"P":1:{s:1:"a";O:1:"D":0:{}',
    'O:1:"T":1:{i:0;O:1:"D":0:{}',
] as $data) {
    echo $data, "\n";
    $x = @unserialize($data);
    echo "returned\n";
}
