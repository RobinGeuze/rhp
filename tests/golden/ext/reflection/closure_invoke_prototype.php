<?php
// The prototype of a method's closure.
ob_start(fn ($out) => str_replace(__DIR__ . '/', '', $out));
enum E{case A; function m(){return 1;} static function s(){} } interface HasM{function m();} enum F implements HasM{case A; function m(){}}
foreach([E::A->m(...),E::s(...),E::cases(...),F::A->m(...),fn()=>1,strlen(...)] as $c){ $m=new ReflectionMethod($c,'__invoke'); echo $m; try{ $p=$m->getPrototype(); echo $p->class,'::',$p->name,"\n";}catch(Exception $e){echo $e->getMessage(),"\n";} var_dump($m->hasPrototype(),$m->class);}
