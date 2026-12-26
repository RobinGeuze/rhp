<?php
// `$v .= $v` makes the value a string once, any other pair of operands twice.
set_error_handler(function ($n, $m) { echo "$m\n"; return true; });
class S{function __toString(){echo "S";return "s";}}
function f(){$c=[];$c.=$c;var_dump($c);$c=new S;$c.=$c;var_dump($c);$c=1.5;$c.=$c;var_dump($c);$c=null;$c.=$c;var_dump($c);$c="ab";$c.=$c;var_dump($c);$c=[1];$d=&$c;$c.=$d;var_dump($c);$u.=$u;var_dump($u);$c=[];$x=$c.$c;var_dump($x);$c=new S;$x=$c.$c;$a=[[]];$a[0].=$a[0];var_dump($a);$c=new S;$b=$c;$c.=$b;}
f(); $c=[];$c.=$c;var_dump($c);$c=new S;$c.=$c;
function g(){$c=[];$c=$c.$c;$c=[];$c="$c$c";$c=[];$c.=($c);$c=1.5;$c.=$c;var_dump($c);$c=[];$d=&$c;$c.=$d;$c=[];$d.=$d;var_dump($c);$c=[];$c.=$c.$c;}
g();
