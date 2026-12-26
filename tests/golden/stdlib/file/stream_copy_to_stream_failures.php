<?php
// stream_copy_to_stream(): offsets, lengths and what fails.
ob_start(fn ($out) => str_replace([__DIR__ . '/', sys_get_temp_dir()], ['', 'TMP'], $out));
function errs(){ foreach (stream_last_errors() as $e) echo "   [", $e->code->name, "|", $e->wrapperName, "|", $e->severity, "|", $e->terminating?'T':'-', "] ", $e->message, "\n"; stream_clear_errors(); }
$ctx = stream_context_create(['stream'=>['error_mode'=>StreamErrorMode::Silent,'error_store'=>StreamErrorStore::All]]);
$t=sys_get_temp_dir().'/rhp_scts'; file_put_contents($t,'0123456789');
$r=fn()=>fopen($t,'r'); $w=fn()=>fopen("$t.o",'w');
function go($a,$b,...$x){ global $ctx; var_dump(stream_copy_to_stream($a,$b,...$x)); echo "  pos ",var_export(@ftell($a),1)," ",var_export(@ftell($b),1)," eof ",var_export(feof($a),1),"\n"; }
go($r(),$r(),10); go($r(),$r()); go($w(),$w()); go($r(),$w(),0); go($r(),$w(),null,3); echo file_get_contents("$t.o"),"\n";
go($r(),$w(),2,3); go($r(),$w(),-1,3); go($r(),$w(),5,-1); go($r(),$w(),5,100); go($r(),$w(),100);
try{ go($r(),$w(),-5);}catch(Error $e){echo $e->getMessage(),"\n";}
$a=$r(); fgetc($a); go($a,$w(),4); go($a,$w()); go($a,$w());
$m=fopen('php://memory','r+'); fwrite($m,'abcdef'); rewind($m); go($m,$w(),4); go($m,$r()); 
$m=fopen('php://memory','r'); go($r(),$m);
$m=fopen('php://memory','w+'); go($r(),$m,4); 
$a=fopen('data:,abc','r'); go($a,$w(),null,1); $a=fopen('data:,abc','r'); go($a,$w(),null,9);
$f=$w(); stream_filter_append($f,'string.toupper'); go(fopen('data:,abc','r'),$f); 
$p=popen('printf hi','r'); go($p,$w()); $p=popen('printf hi','r'); go($p,$w(),1,1);
var_dump(stream_copy_to_stream($r(),$r(),10,0,$ctx)); errs(); var_dump(stream_copy_to_stream($w(),$w(),10,0,$ctx)); errs();
var_dump(stream_copy_to_stream(popen('printf hi','r'),$w(),1,1,$ctx)); errs();
$ex=stream_context_create(['stream'=>['error_mode'=>StreamErrorMode::Exception]]);
try{ var_dump(stream_copy_to_stream($r(),$r(),10,0,$ex)); }catch(StreamException $e){ echo get_class($e),$e->getCode(),$e->getMessage(),"\n";}
class U{public $context;static $n=1; function stream_open(){return true;} function stream_write($d){return self::$n;} function stream_read($n){return self::$n===7?false:'xx';} function stream_eof(){return false;} function stream_flush(){return true;}}
stream_wrapper_register('uu','U');
go($r(),fopen('uu://','w')); U::$n=0; go($r(),fopen('uu://','w')); U::$n=false; go($r(),fopen('uu://','w')); U::$n=7; go(fopen('uu://','r'),$w());
unlink($t); unlink("$t.o");
