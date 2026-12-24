<?php
// php://output, memory and data: streams, STDIN, directories and failed seeks.
chdir(sys_get_temp_dir()); @mkdir('rhp_stream_layer'); chdir('rhp_stream_layer');
set_error_handler(function($n,$m){echo "  [$n $m]\n"; return true;});
function t($l, callable $f) { echo "$l: "; try { $r=$f(); var_dump($r); } catch (Throwable $e) { echo get_class($e),': ',$e->getMessage(),"\n"; } }
foreach (['php://memory','php://temp','data:,abc'] as $u) {
 echo "== $u\n";
 $s=fopen($u,'w+'); fwrite($s,'abc');
 t('end max', fn()=>fseek($s,PHP_INT_MAX,SEEK_END)); t('tell', fn()=>ftell($s)); t('read',fn()=>fread($s,2)); t('eof',fn()=>feof($s));
 t('set max', fn()=>fseek($s,PHP_INT_MAX)); t('tell', fn()=>ftell($s)); t('cur', fn()=>fseek($s,5,SEEK_CUR)); t('tell', fn()=>ftell($s));
 t('end -2', fn()=>fseek($s,-2,SEEK_END)); t('tell', fn()=>ftell($s)); t('end min', fn()=>fseek($s,PHP_INT_MIN,SEEK_END)); t('tell', fn()=>ftell($s));
}
echo "== trunc data\n"; $s=fopen('data:,abcdef','r'); t('trunc',fn()=>ftruncate($s,3)); t('get',fn()=>stream_get_contents($s)); t('trunc',fn()=>ftruncate($s,8)); rewind($s); t('get',fn()=>stream_get_contents($s)); t('stat',fn()=>fstat($s)['size']); t('statm',fn()=>fstat($s)['mode']);
$s=fopen('php://memory','r'); t('trunc ro mem',fn()=>ftruncate($s,3)); $s=fopen('php://temp','r'); t('trunc ro temp',fn()=>ftruncate($s,3)); $s=fopen('data:,abc','r+'); t('w data',fn()=>fwrite($s,'x'));t('trunc',fn()=>ftruncate($s,1));
echo "== output\n";
foreach (['php://output','PHP://OUTPUT'] as $u) foreach (['r','w','a+','x'] as $m) { $s=fopen($u,$m); t("meta $m",fn()=>stream_get_meta_data($s)); t('read',fn()=>fread($s,3)); t('eof',fn()=>feof($s)); t('gets',fn()=>fgets($s)); t('getc',fn()=>fgetc($s)); t('sgc',fn()=>stream_get_contents($s)); t('pass',fn()=>fpassthru($s)); t('tell',fn()=>ftell($s)); t('seek',fn()=>fseek($s,0)); t('rewind',fn()=>rewind($s)); t('cur',fn()=>fseek($s,3,SEEK_CUR)); t('stat',fn()=>fstat($s)); t('lock',fn()=>flock($s,LOCK_EX)); t('sup',fn()=>stream_supports_lock($s)); t('trunc',fn()=>ftruncate($s,0)); t('w',fn()=>fwrite($s,"out\n")); t('tell',fn()=>ftell($s)); t('flush',fn()=>fflush($s)); t('sync',fn()=>fsync($s)); t('tty',fn()=>stream_isatty($s)); t('blk',fn()=>stream_set_blocking($s,false)); t('to',fn()=>stream_set_timeout($s,1)); t('wb',fn()=>stream_set_write_buffer($s,0)); t('rb',fn()=>stream_set_read_buffer($s,0)); t('cs',fn()=>stream_set_chunk_size($s,10)); t('islocal',fn()=>stream_is_local($s));
 t('select',function() use($s){ $r=null;$w=[$s];$e=null; return stream_select($r,$w,$e,0);}); t('select r',function() use($s){ $r=[$s];$w=null;$e=null; return stream_select($r,$w,$e,0);});
 t('close',fn()=>fclose($s)); }
file_put_contents('f','content');
t('copy from',fn()=>copy('php://output','g')); t('copy to',fn()=>copy('f','php://output')); t('file',fn()=>file('php://output')); t('readfile',fn()=>readfile('php://output')); t('fgc',fn()=>file_get_contents('php://output')); t('fgc off',fn()=>file_get_contents('php://output',false,null,1)); t('fpc',fn()=>file_put_contents('php://output',"x\n")); t('fpcL',fn()=>file_put_contents('php://output',"x\n",LOCK_EX)); t('fpcA',fn()=>file_put_contents('php://output',"x\n",FILE_APPEND|LOCK_EX));
t('scs',function(){ $o=fopen('php://output','w'); $f=fopen('f','r'); return [stream_copy_to_stream($f,$o), stream_copy_to_stream($o,$f)];});
t('md5',fn()=>md5_file('php://output')); t('hash',fn()=>hash_file('md5','php://output')); t('parse',fn()=>parse_ini_file('php://output'));
t('proc',function(){ $p=proc_open(['true'],[1=>fopen('php://output','w')],$x); return is_resource($p)?proc_close($p):$p;});
echo "== stdin\n"; t('w STDIN',fn()=>fwrite(STDIN,'abc')); t('w ro',function(){$f=fopen('f','r'); return fwrite($f,'zz');});
echo "== dir\n"; $d=fopen('.','r'); t('gets',fn()=>fgets($d)); t('eof',fn()=>feof($d)); t('gets',fn()=>fgets($d)); t('read',fn()=>fread($d,10)); t('sgc',fn()=>stream_get_contents($d)); t('getc',fn()=>fgetc($d)); t('rewind',fn()=>rewind($d)); t('eof',fn()=>feof($d)); t('line',fn()=>stream_get_line($d,100,"\n")); t('eof',fn()=>feof($d)); 
t('md5dir',fn()=>md5_file('.')); t('sha1dir',fn()=>sha1_file('.')); t('hashdir',fn()=>hash_file('sha1','.')); t('hmac',fn()=>hash_hmac_file('sha1','.','k')); t('crc',fn()=>md5_file('nofile'));
echo "== modes\n"; t('foo zz',fn()=>fopen('foo://x','zz')); t('foo r',fn()=>fopen('foo://x','r')); t('f zz',fn()=>fopen('f','zz')); t('x://',fn()=>fopen('x://a','r')); t('x:// w',fn()=>file_put_contents('x://a','r')); t('glob',fn()=>fopen('glob://*','r'));
echo "== seek\n"; file_put_contents('n','0123456789'); $f=fopen('n','r+'); fread($f,2); t('neg',fn()=>fseek($f,-100,SEEK_CUR)); t('tell',fn()=>ftell($f)); t('neg end',fn()=>fseek($f,-100,SEEK_END)); t('tell',fn()=>ftell($f)); fwrite($f,'xx'); fclose($f); t('n',fn()=>file_get_contents('n'));
file_put_contents('n','0123456789'); $f=fopen('n','r+'); fread($f,2); t('neg',fn()=>fseek($f,-100)); t('tell',fn()=>ftell($f)); t('r',fn()=>fread($f,2)); fwrite($f,'xx'); t('neg end',fn()=>fseek($f,-100,SEEK_END)); t('r',fn()=>fread($f,2)); fclose($f); t('n',fn()=>file_get_contents('n'));
echo "== filters\n"; $f=fopen('n','r+'); stream_filter_append($f,'convert.base64-encode',STREAM_FILTER_READ); t('seek',fn()=>fseek($f,3)); t('seek0',fn()=>fseek($f,0)); t('rewind',fn()=>rewind($f)); $o=fopen('php://output','w'); stream_filter_append($o,'convert.base64-encode'); t('seek',fn()=>fseek($o,3)); t('rewind',fn()=>rewind($o)); t('c',fn()=>fclose($o));
echo "== sendto\n"; [$a,$b]=stream_socket_pair(STREAM_PF_UNIX,STREAM_SOCK_STREAM,0); stream_filter_append($a,'string.toupper',STREAM_FILTER_WRITE); t('plain',fn()=>stream_socket_sendto($a,'abc')); t('oob',fn()=>stream_socket_sendto($a,'abc',STREAM_OOB)); t('addr',fn()=>stream_socket_sendto($a,'abc',0,'127.0.0.1:1')); t('rd',fn()=>fread($b,10));
stream_set_blocking($b,false); stream_filter_append($b,'string.toupper',STREAM_FILTER_READ); fwrite($a,'defg'); t('recv',fn()=>stream_socket_recvfrom($b,10)); t('peek',fn()=>stream_socket_recvfrom($b,10,STREAM_PEEK));
fwrite($a,'copyme'); fflush($a); file_put_contents('f','file data'); $src=fopen('f','r'); t('copy filt',fn()=>stream_copy_to_stream($src,$a)); t('rd',fn()=>fread($b,100));
foreach (glob('*') as $x) unlink($x); chdir('..'); rmdir('rhp_stream_layer');
