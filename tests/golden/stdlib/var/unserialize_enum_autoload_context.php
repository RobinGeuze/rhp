<?php
// An enum's autoloader has its own unserialize() context.
class Init { public bool $ready = false; public function __unserialize(array $d): void { $this->ready = true; } }
enum Backed: string { case Foo = Value::FOO; }
spl_autoload_register(function ($c) {
    echo $c, ' ';
    var_dump(unserialize('O:4:"Init":0:{}')->ready);
    eval($c === 'Pure' ? 'enum Pure { case Foo; }' : 'class Value { const FOO = "foo"; }');
});
foreach (['E:8:"Pure:Foo";', 'E:10:"Backed:Foo";'] as $e) {
    $d = unserialize('a:3:{i:0;' . $e . 'i:1;O:8:"stdClass":0:{}i:2;r:3;}');
    var_dump($d[1] === $d[2], $d[0]);
}
