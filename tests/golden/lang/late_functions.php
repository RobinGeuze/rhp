<?php
// A function declared in the namespace after a call resolved to the
// global one: the call site keeps what it found.
namespace N; function t(){ return array_map(fn($x)=>$x,[1]); } echo json_encode(t()); eval('namespace N; function array_map($a,$b){ return "late"; }'); echo json_encode(t()); echo json_encode(array_map(fn($x)=>$x,[1])); function p(){ return sprintf('%d',5); } echo p(); eval('namespace N; function sprintf(...$a){ return "late"; }'); echo p();
echo "\n", t2(); function t2(){ return strtoupper("a"); }
eval('namespace N; function strtoupper($a){ return "late"; }'); echo t2(), "\n";
