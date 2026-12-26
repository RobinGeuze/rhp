<?php
// Defaults that are builtin constants: those of properties and class
// constants are checked at compile time, those of parameters are not.
ob_start(fn($s) => str_replace(__DIR__ . '/', '', $s), 1);
foreach(['class R4{ public int $x=PHP_VERSION; }','function f1(int $x=PHP_VERSION){}','function f2(string $x=PHP_VERSION){} echo f2(...) instanceof Closure;','class R5{ public float $x=PHP_INT_MAX; } var_dump(new R5);','function f3(float $x=PHP_INT_SIZE){ var_dump($x);} f3();','namespace N; class R6{ public int $x=PHP_VERSION; }','namespace N; class R7{ public int $x=\PHP_VERSION; }', 'function f4(int $x=(PHP_VERSION)){}','class R8{ public int $x=E_ALL; public ?string $y=M_PI; }', 'class R9{ function __construct(public int $x=PHP_OS){} }','class R10{ const int X=PHP_OS; }','function f5(int $x=PHP_OS){ echo $x; } f5();'] as $i=>$c) { $p=pcntl_fork(); if(!$p){ try { eval($c); } catch (Throwable $e) { echo $e->getMessage(); } echo "|$i\n"; exit; } pcntl_waitpid($p,$s); }
