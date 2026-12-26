<?php
// An uninitialized typed static property, read and written every way.
class A { static int $i; static ?A $o; static array $a; public $p=1; }
foreach (['A::$i;','echo A::$i;','A::$i++;','A::$i += 1;','A::$a[1];','A::$a[]=1;','A::$o->p;','A::$o->p=1;','A::$o?->p;','A::$o->p->q=1;','A::$o->p[1]=2;','unset(A::$o->p);','isset(A::$i);','$x=A::$i ?? 5;','$n="i"; A::$$n++;','$n="i"; $y=A::$$n;','$r=&A::$a;','A::$i ??= 3; echo A::$i;'] as $c) { echo "$c => "; try { eval($c); echo "ok\n"; } catch (Error $e) { echo $e->getMessage(), "\n"; } }
