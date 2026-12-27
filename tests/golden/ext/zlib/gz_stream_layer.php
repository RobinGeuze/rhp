<?php
// gz streams under the stream layer: flushes, locks, seeks, modes and what they open.
chdir(sys_get_temp_dir()); @mkdir('rhp_gz_layer'); chdir('rhp_gz_layer');
function sh($l,$v){ echo "$l: "; var_dump($v); }
set_error_handler(function($n,$m){echo "  [$n $m]\n"; return true;});
$f='rhp_gz1.gz';
// empty write
$g=fopen("compress.zlib://$f",'w'); sh('close',fclose($g)); sh('size',filesize($f)); clearstatcache();
$g=fopen("compress.zlib://$f",'w'); sh('flush',fflush($g)); sh('close',fclose($g)); sh('size',filesize($f)); clearstatcache();
$g=gzopen($f,'w'); $m=stream_get_meta_data($g); var_dump($m); sh('w',gzwrite($g,"hello")); clearstatcache(); sh('size before',filesize($f)); fflush($g); clearstatcache(); sh('size flushed',filesize($f));
sh('seek',fseek($g,20)); sh('tell',ftell($g)); sh('seek back',fseek($g,2)); sh('tell',ftell($g)); sh('end',fseek($g,0,SEEK_END)); sh('cur',gzseek($g,5,SEEK_CUR)); sh('tell',ftell($g)); sh('read on w',fread($g,3)); sh('eof',feof($g)); sh('gets',fgets($g));
sh('lock',flock($g,LOCK_EX)); sh('sup',stream_supports_lock($g)); $h=fopen($f,'r'); sh('other lock',flock($h,LOCK_EX|LOCK_NB)); 
sh('stat',fstat($g)); sh('sync',fsync($g)); sh('trunc',ftruncate($g,0));
sh('close',gzclose($g)); sh('other lock',flock($h,LOCK_EX|LOCK_NB)); fclose($h);
sh('data',md5(file_get_contents("compress.zlib://$f"))); sh('fgcoff',file_get_contents("compress.zlib://$f",false,null,2,3)); sh('fgcoff',file_get_contents("compress.zlib://$f",false,null,-2)); sh('past',file_get_contents("compress.zlib://$f",false,null,100));
$g=fopen("compress.zlib://$f",'r'); var_dump(stream_get_meta_data($g)); sh('w on r',fwrite($g,'x')); sh('gzwrite on r',gzwrite($g,'x')); sh('flush',fflush($g)); sh('r',fread($g,100)); sh('eof',feof($g)); sh('r',fread($g,100)); sh('eof',feof($g));
sh('rewind',rewind($g)); sh('eof',feof($g)); sh('gets',fgets($g)); sh('eof',feof($g)); sh('tell',ftell($g)); sh('neg',fseek($g,-1)); sh('tell',ftell($g)); sh('far',fseek($g,1000)); sh('tell',ftell($g)); sh('c',fgetc($g)); sh('eof',feof($g));sh('tell',ftell($g)); sh('cur neg',fseek($g,-5000,SEEK_CUR)); sh('tell',ftell($g)); sh('close',fclose($g));
// append
$g=fopen("compress.zlib://$f",'a'); sh('tell',ftell($g)); fwrite($g,"app\n"); sh('tell',ftell($g)); sh('close',fclose($g)); sh('sz',filesize($f)); sh('lines',count(file("compress.zlib://$f"))); sh('gzfile',count(gzfile($f)));
foreach (['x','c','r+','w+','q','','rw','wr','w9','w1h','rb','wb','wT','xb'] as $mo) { foreach (['fopen','gzopen'] as $fn) { echo "$fn $mo\n"; try { $g=$fn($fn=='fopen'?"compress.zlib://$f":$f,$mo); if ($g) { var_dump((int)$g, stream_get_meta_data($g)['mode'], fwrite($g,"abc"), fread($g,2), fclose($g)); } else var_dump($g);} catch (Throwable $e) { echo get_class($e),$e->getMessage(),"\n"; } } }
foreach ([5,'9','x',-3,33,1.5,2.0,null,[],new stdClass, true] as $lv) { $c=stream_context_create(['zlib'=>['level'=>$lv]]); try { $g=fopen("compress.zlib://$f",'w',false,$c); fwrite($g,str_repeat('abc ',100)); fclose($g); clearstatcache(); echo filesize($f),"\n"; } catch (Throwable $e) { echo $e->getMessage(),"\n"; } }
// other wrappers (byte 9 of a gzip header is the system zlib was built for)
foreach (["data:text/plain,abc","data://text/plain;base64,".base64_encode(substr_replace(gzencode("zipped"), "\x03", 9, 1)),"php://memory","php://temp","php://output","php://stdin","nofile","/","foo://x","http://127.0.0.1:1/","compress.zlib://$f","compress.bzip2://$f","php://filter/read=string.toupper/resource=$f","php://nope","glob://*","phar://x"] as $u) foreach(['r','w'] as $mo) { if ($u=='php://stdin'||$u=='/'&&$mo=='w') continue; echo "== $u $mo\n"; try { $g=fopen("compress.zlib://$u",$mo); if ($g) { var_dump((int)$g); var_dump(fwrite($g,"ab"), fread($g,10)); var_dump(fclose($g)); } $g=gzopen($u,$mo); if ($g) { var_dump((int)$g,fwrite($g,"ab"), fread($g,10), fclose($g)); } } catch (Throwable $e) { echo $e->getMessage(),"\n"; } }
@unlink('x');@unlink("compress.zlib:"); 
file_put_contents($f, substr(gzencode(str_repeat("hello world\n",3000)),0,60));
$g=gzopen($f,'r'); while(!feof($g)) { $x=fread($g,1000); if ($x===''||$x===false) {var_dump($x);break;} echo strlen($x),' '; } fclose($g);
sh('fgc',strlen(file_get_contents("compress.zlib://$f"))); sh('gzfile',count(gzfile($f))); sh('file',count(file("compress.zlib://$f"))); ob_start(); $r=readgzfile($f); ob_end_clean(); sh('rgz',$r); ob_start(); $r=readfile("compress.zlib://$f"); ob_end_clean(); sh('rf',$r);
sh('copy',copy("compress.zlib://$f",'rhp_out')); sh('sz',filesize('rhp_out')); sh('copy',copy('rhp_out',"compress.zlib://$f")); clearstatcache(); sh('sz',filesize($f));
sh('put',file_put_contents("compress.zlib://$f","data")); sh('put',file_put_contents("compress.zlib://$f","data",FILE_APPEND|LOCK_EX)); sh('put',file_put_contents("compress.zlib://$f","data",LOCK_EX)); sh('get',file_get_contents("compress.zlib://$f"));
$g=gzopen($f,'w'); $h=stream_filter_append($g,'string.toupper'); fwrite($g,"filtered"); fclose($g); sh('get',file_get_contents("compress.zlib://$f"));
$g=gzopen($f,'r'); stream_filter_append($g,'string.rot13'); sh('r',fread($g,4)); sh('seek',fseek($g,1)); sh('r',fread($g,40)); sh('eof',feof($g)); fclose($g);
var_dump(count(get_resources())); var_dump((int)fopen('php://memory','r'));
$g=gzopen($f,'w'); $r=get_resources(); foreach($r as $i=>$x) if(get_resource_type($x)=='stream'&&$i>3) echo $i-(int)$g,' ',stream_get_meta_data($x)['stream_type'],"\n";
foreach (glob('*') as $x) unlink($x); chdir('..'); rmdir('rhp_gz_layer');
