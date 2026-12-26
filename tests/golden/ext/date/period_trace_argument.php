<?php
// The string a DatePeriod is made from, converted, is what a trace shows.
ob_start(fn ($out) => str_replace(__DIR__ . '/', '', $out));
function f(){ new DatePeriod(null);} try{f();}catch(Throwable $e){echo str_replace(__DIR__,'',$e),"\n";}
try{new DatePeriod('x');}catch(Throwable $e){echo str_replace(__DIR__,'',$e),"\n";}
try{new DatePeriod(1,2,3,4,5);}catch(Throwable $e){echo str_replace(__DIR__,'',$e),"\n";}
foreach([null,1,2.5,true,'x'] as $v){ try{ new DatePeriod($v,1); }catch(Throwable $e){ echo $e->getMessage(),' ',explode("\n",str_replace(__DIR__,'',$e->getTraceAsString()))[0],"\n"; } }
