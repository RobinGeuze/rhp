<?php
// The value of an assignment is a copy: no array in itself.
ob_start(fn ($out) => str_replace(__DIR__ . '/', '', $out));
function c(){ $a[] = $b = &$a; var_dump($a,$b); } c();
function d(){ $a=[1]; $t=&$a; $a[] = $t = $a; var_dump($a); $a['x'] = ($t = [7]); var_dump($a); $a['y']['z'] = $t = &$a; var_dump($a);} d();
class D{function __construct(public $n){} function __destruct(){echo "d$this->n\n";}} function e(){ $x=[new D(1)]; $x[0]=$b=new D(2); echo "-\n"; $x[0]=$b=null; echo "--\n"; } e();
