<?php
// array_key_exists() frees its second operand first.
ob_start(fn ($out) => str_replace(__DIR__ . '/', '', $out));
class D{function __construct(public $n=0){} function __destruct(){echo "d{$this->n}\n";}}
function f(){
try{ var_dump(array_key_exists(new D(1),[new D(2)])); }catch(Error $e){echo $e->getMessage(),"\n";} echo "-\n"; unset($e);
} f(); $k=new D(3); var_dump(@array_key_exists("x",[new D(4)])); $f="array_key_exists"; try{ $f(new D(5),[new D(6)]); }catch(Error $e){echo $e->getMessage(),"
";} unset($e);
