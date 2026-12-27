<?php
// The reference in a temporary array goes with the array.
class D{ function __construct(public $n,$s=null){} function __destruct(){ echo "~$this->n\n"; } }
function f_arr($x):array{ return is_array($x)?$x:[$x]; }
function a(){ $d=[new D(1)]; $o=new D(2); if(@array_key_exists('1',f_arr([1,new D(3),&$d]))) echo "t\n"; echo "end\n"; } a(); echo "--\n";
function b(){ $d=[new D(1)]; $o=new D(2); f_arr([1,new D(3),&$d]); echo "end\n"; } b(); echo "--\n";
function c(){ $d=[new D(1)]; $o=new D(2); $z=[&$d]; $z=null; echo "end\n"; } c(); echo "--\n";
function d(){ $d=[new D(1)]; $o=new D(2); if(array_key_exists('1',[1,&$d])) echo "t\n"; echo "end\n"; } d(); echo "--\n";
function e(){ $d=new D(1); $o=new D(2); $x=count([&$d]); echo "end\n"; } e(); echo "--\n";
function f(){ $d=new D(1); $o=new D(2); if([&$d]); echo "end\n"; } f(); echo "--\n";
