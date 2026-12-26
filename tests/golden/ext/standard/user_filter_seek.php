<?php
// php_user_filter::seek(), and the class stream_filter_register() takes.
ob_start(fn ($s) => str_replace(__FILE__, 'F', $s));
class A extends php_user_filter {
  function filter($in,$out,&$consumed,bool $closing): int { while($b=stream_bucket_make_writeable($in)){ $consumed+=$b->datalen; stream_bucket_append($out,$b);} return PSFS_PASS_ON; }
  function seek(int $o,int $w,int $c): bool { echo "seek($o,$w,$c) "; var_dump($this->stream); return $o != 4; }
}
class B { function filter($in,$out,&$consumed,bool $closing): int { while($b=stream_bucket_make_writeable($in)){ $consumed+=$b->datalen; stream_bucket_append($out,$b);} return PSFS_PASS_ON; } }
class C extends A { function seek(int $o,int $w,int $c): bool { throw new Exception("x"); } }
class D extends A { private $x; public function onCreate(): bool { return true; } }
abstract class E1 {} interface I1 {} trait T1 {} enum En {}
foreach (['A','B','C'] as $c) var_dump(stream_filter_register("t.$c",$c));
var_dump(stream_filter_register("t.A",'B'));
foreach ([['',''],['','c'],['a',''],['a','b'],['','A'],['q','E1'],['q','I1'],['q','T1'],['q','En'],["q\0r","A\0B"],['z','a']] as $a) { try { var_dump(stream_filter_register(...$a)); } catch(Throwable $e) { echo get_class($e),': ',$e->getMessage(),"\n"; } }
$path = tempnam(sys_get_temp_dir(), 'flt');
file_put_contents($path,'0123456789');
foreach (['A','B','C'] as $c) foreach ([STREAM_FILTER_READ,STREAM_FILTER_WRITE,3] as $m) {
 echo "== $c $m\n";
 $h=fopen($path,'r+'); stream_filter_append($h,"t.$c",$m);
 try { var_dump(fread($h,2)); var_dump(fseek($h,1)); var_dump(ftell($h),fread($h,2)); var_dump(fseek($h,4)); var_dump(ftell($h), fread($h,2)); var_dump(fseek($h,1,SEEK_CUR)); var_dump(rewind($h)); var_dump(fseek($h,-2,SEEK_END)); var_dump(fread($h,9));var_dump(feof($h)); } catch(Exception $e) { echo "EX ",$e->getMessage(),"\n"; }
 fclose($h);
}
$o=new php_user_filter; var_dump($o->seek(1,2,3));
foreach ([[],[1],[1,2,3,4],['x',1,2]] as $a) try { var_dump($o->seek(...$a)); } catch(Throwable $e) { echo get_class($e),': ',$e->getMessage(),"\n"; }
echo new ReflectionClass('php_user_filter');
unlink($path);
