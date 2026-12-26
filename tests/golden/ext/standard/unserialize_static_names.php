<?php
// unserialize(): a key that names a static or a virtual property.
ob_start(fn($b) => str_replace(__DIR__ . '/', '', $b));
class ST { public static $st = 1; public $a; }
var_dump(unserialize('O:2:"ST":1:{s:2:"st";i:5;}'));
#[AllowDynamicProperties] class ST2 { public static $st = 1; protected static $pr=2; private static $pv=3; }
var_dump(unserialize('O:3:"ST2":3:{s:2:"st";i:5;s:2:"pr";i:6;s:2:"pv";i:7;}'));
readonly class ST3 { public static function x(){} } 
try { var_dump(unserialize('O:3:"ST3":1:{s:2:"st";i:5;}')); } catch (Error $e) { echo $e->getMessage(); }
final class V { public int $v { get => 1; } }
try { var_dump(unserialize("O:1:\"V\":1:{s:1:\"v\";i:5;}")); } catch (Error $e) { echo $e->getMessage(); }
