<?php
// bzerrno(), bzerrstr() and bzerror() take a bz2 stream only.
ob_start(fn ($s) => str_replace(__FILE__, 'F', $s));
$t=tempnam(sys_get_temp_dir(),'bz'); file_put_contents($t,bzcompress('hello world'));
$b=bzopen($t,'r'); $p=fopen($t,'r'); $c=fopen($t,'r'); fclose($c); $bc=bzopen($t,'r'); bzclose($bc); $w=fopen("compress.bzip2://$t",'r'); $m=fopen('php://memory','w+'); $d=opendir('/tmp');
foreach (['bzerrno','bzerrstr','bzerror'] as $f) foreach (['b'=>$b,'p'=>$p,'c'=>$c,'bc'=>$bc,'w'=>$w,'m'=>$m,'ctx'=>stream_context_create(),'str'=>'x','null'=>null,'std'=>new stdClass] as $k=>$s) { echo "$f $k: "; try { var_dump($f($s)); } catch (Throwable $e) { echo get_class($e),': ',$e->getMessage(),"\n"; } }
foreach([[1],[0],[10],[4,-1],[4,251],[4,250]] as $a) try { var_dump(strlen(bzcompress('x',...$a))); } catch(Throwable $e){echo $e->getMessage(),"\n";}
// used the wrong way round; a bz2 stream never closes well
var_dump(bzwrite($b, ''), bzwrite($b, 'x'), bzerror($b), bzread($b, 0), bzread($b, 5), bzerrno($b), bzclose($b));
$b = bzopen($t, 'w');
var_dump(bzread($b), bzerrstr($b), bzwrite($b, 'abc', 2), bzerrno($b), bzflush($b), bzclose($b), bzdecompress(file_get_contents($t)));
file_put_contents($t, 'not bzip2');
$b = bzopen($t, 'r');
var_dump(bzread($b), bzerror($b), bzread($b, 0), bzread($b));
try {
    bzread($b, -1);
} catch (ValueError $e) {
    echo $e->getMessage(), "\n";
}
unlink($t);
