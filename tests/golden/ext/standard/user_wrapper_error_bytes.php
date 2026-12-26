<?php
eval("class W\xe9 { public \$context; function stream_open(\$p,\$m,\$o,&\$op){return false;} function dir_opendir(\$p,\$o){return false;} }
class X\xe9 {public \$context;} class Y\xe9 {public \$context; function stream_open(\$p,\$m,\$o,&\$op){return true;} function stream_read(\$n){return str_repeat('a',\$n+1);} function stream_eof(){return true;} function stream_write(\$d){return 99;} function stream_stat(){return [];}}");
foreach(['wa'=>"W\xe9",'xa'=>"X\xe9",'ya'=>"Y\xe9"] as $s=>$c) stream_wrapper_register($s,$c);
set_error_handler(function($n,$m){if(str_contains($m,"include_path"))return true;echo bin2hex($m)===bin2hex(mb_scrub($m))?'':'raw ',str_replace("\xe9",'<e9>',$m),"\n";return true;});
foreach(['wa','xa'] as $s){ fopen("$s://a",'r'); opendir("$s://a"); @include "$s://a"; file_get_contents("$s://a"); dir("$s://a");}
$f=fopen('ya://a','r+'); fwrite($f,'abc'); fread($f,10);
