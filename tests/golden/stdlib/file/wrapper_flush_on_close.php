<?php
// What a failed flush, lock or write of a user wrapper makes of
// fclose(), file_put_contents() and copy().
ob_start(fn ($out) => str_replace([__DIR__ . '/', sys_get_temp_dir()], ['', 'TMP'], $out));
class W { public $context; static $flush=false; static $lock=true; static $w=null;
 function stream_open($p,$m,$o,&$x){ echo "open $p $m\n"; return true;}
 function stream_write($d){ echo "write $d\n"; return self::$w ?? strlen($d);}
 function stream_read($n){ static $k=0; return $k++ ? '' : 'abc';}
 function stream_eof(){ return true;}
 function stream_flush(){ echo "flush\n"; return self::$flush;}
 function stream_close(){ echo "close\n";}
 function stream_lock($op){ echo "lock $op\n"; return self::$lock;}
 function stream_stat(){ return [];}
 function url_stat(){ return false;}
}
stream_wrapper_register('ww','W');
foreach([false,true] as $f){ W::$flush=$f;
 var_dump(file_put_contents('ww://a','xyz'));
 var_dump(file_put_contents('ww://a','xyz',LOCK_EX));
 var_dump(file_put_contents('ww://a','xyz',LOCK_EX|FILE_APPEND));
 var_dump(file_put_contents('ww://a',''));
 $h=fopen('ww://a','w'); fwrite($h,'q'); var_dump(fclose($h));
 $h=fopen('ww://a','w'); var_dump(fclose($h));
 $h=fopen('ww://a','r'); fread($h,1); var_dump(fclose($h));
 var_dump(copy(__FILE__.'.x','ww://b'));
 var_dump(copy('data:,hello','ww://b'));
}
W::$lock=false; var_dump(file_put_contents('ww://a','xyz',LOCK_EX));
W::$w=1; var_dump(file_put_contents('ww://a','xyz'));
var_dump(copy('data:,hello','ww://b'));
W::$w=0; var_dump(file_put_contents('ww://a','xyz'));
W::$w=false; var_dump(file_put_contents('ww://a','xyz'));
class N { public $context; function stream_open(){return true;} function stream_write($d){return strlen($d);} }
stream_wrapper_register('nn','N');
var_dump(file_put_contents('nn://a','xyz',LOCK_EX));
var_dump(file_put_contents('nn://a','xyz'));
$h=fopen('nn://a','w'); fwrite($h,'q'); var_dump(fclose($h));
$h=fopen('nn://a','w'); var_dump(fflush($h)); var_dump(fclose($h));
var_dump(file_put_contents('php://memory','xyz',LOCK_EX));
var_dump(file_put_contents('php://output',"xyz\n",LOCK_EX));
$d=opendir('.'); var_dump(fclose($d)); 
$t=sys_get_temp_dir().'/rhp_wrapper_flush'; file_put_contents($t,'x');
$src=fopen($t,'w'); var_dump(file_put_contents($t.'2',$src)); fclose($src);
$src=fopen('data:,abc','r'); var_dump(file_put_contents($t.'2',$src), file_get_contents($t.'2'));
var_dump(file_put_contents($t.'2',$src));
unlink($t); unlink($t.'2');
