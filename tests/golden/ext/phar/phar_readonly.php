<?php
// What Phar and PharFileInfo answer for an executable archive while
// phar.readonly is on, extractTo() and convertToData() included.
umask(022);
date_default_timezone_set("UTC");
$d = sys_get_temp_dir() . "/rhp_phar_readonly_" . getmypid();
mkdir($d);
$d = realpath($d);
chdir($d);
register_shutdown_function(function () use ($d) {
    exec("chmod -R u+w " . escapeshellarg($d) . "; rm -rf " . escapeshellarg($d));
});
ob_start(fn($s) => str_replace($d, "DIR", $s));
function t($n,$f){ try{ echo $n,": "; echo json_encode($f(),JSON_INVALID_UTF8_SUBSTITUTE|JSON_UNESCAPED_SLASHES),"
"; }catch(Throwable $e){ echo get_class($e),": ",$e->getMessage(),"
"; } }
function phar(array $files): string {
  $m=$c=''; foreach($files as $n=>[$data,$gz]) { $raw=$gz?gzdeflate($data):$data; $c.=$raw;
    $m.=pack('V',strlen($n)).$n.pack('VVVVVV',strlen($data),1000,strlen($raw),crc32($data),0644|($gz?0x1000:0),0); }
  $m=pack('V',count($files))."\x11\x10".pack('VVV',0x10000,0,0).$m;
  $all="<?php __HALT_COMPILER(); ?>\r\n".pack('V',strlen($m)).$m.$c;
  return $all.hash('sha1',$all,true).pack('V',2).'GBMB';
}
file_put_contents('r.phar',phar(['a.txt'=>['hello hello hello',true],'d/b.txt'=>['b',false],'e/'=>['',false]]));
$ph="$d/r.phar"; $p=new Phar($ph); $i=$p['a.txt'];
t('buffering',fn()=>[$p->getModified(),$p->isBuffering(),$p->startBuffering(),$p->isBuffering()]);
foreach([['stopBuffering'],['delete','x'],['setAlias','x'],['setStub','x'],['setDefaultStub'],['setDefaultStub','a'],['setSignatureAlgorithm',1],['compress',4096],['compress',5],['decompress'],['compressFiles',4096],['decompressFiles'],['copy','a','b'],['setMetadata',1],['delMetadata'],['addEmptyDir','q'],['addEmptyDir','.phar/q'],['addFile','r.phar'],['addFile','/nope'],['addFromString','q','r'],['addFromString','.phar/q','r'],['buildFromDirectory',$d],['buildFromIterator',new ArrayIterator([])],['convertToExecutable'],['offsetSet','a','b'],['offsetUnset','a'],['convertToData'],['convertToData',1]] as $c) t($c[0],fn()=>$p->{$c[0]}(...array_slice($c,1)));
foreach([['chmod',0777],['setMetadata',1],['delMetadata'],['compress',4096],['decompress'],['compress',9]] as $c) t($c[0],fn()=>$i->{$c[0]}(...array_slice($c,1)));
t('decompress stored',fn()=>$p['d/b.txt']->decompress()); t('dir',fn()=>$p['e']->compress(4096)); t('dir',fn()=>$p['d']->chmod(1));
t('extract',fn()=>[$p->extractTo("$d/o",'a.txt'),file_get_contents('o/a.txt')]); t('extract',fn()=>$p->extractTo("$d/o",'a.txt')); t('extract',fn()=>$p->extractTo("$d/o",'nope'));
t('extract',fn()=>[$p->extractTo("$d/all"),scandir('all'),scandir('all/d')]);
t('to tar',fn()=>$p->convertToData(Phar::TAR)->getPath()); t('to zip',fn()=>$p->convertToData(Phar::ZIP)->getPath());
t('to tar.gz',fn()=>$p->convertToData(Phar::TAR,Phar::GZ)->getPath());
t('read',function(){ $r=[]; foreach(['r.tar','r.zip','r.tar.gz'] as $f) { copy($f,"n$f"); $x=new PharData("n$f"); $r[]=[count($x),$x['a.txt']->getContent(),decoct($x['a.txt']->getPerms()),$x['a.txt']->isCompressed(),$x['e']->isDir()]; } return $r; });
t('unlink',fn()=>Phar::unlinkArchive($ph)); unset($p,$i);
t('unlink',fn()=>[Phar::unlinkArchive($ph),file_exists($ph)]); t('unlink',fn()=>Phar::unlinkArchive($ph)); t('unlink',fn()=>Phar::unlinkArchive("a\0"));
file_put_contents('no.txt','x'); t('unlink',fn()=>Phar::unlinkArchive('no.txt'));
$s=Phar::createDefaultStub('i.php','w.php'); t('stub',fn()=>[strlen($s),md5($s),strlen(Phar::createDefaultStub()),strlen(PharData::createDefaultStub('x'))]);
t('stub',fn()=>Phar::createDefaultStub(str_repeat('a',401))); t('stub',fn()=>Phar::createDefaultStub('a',str_repeat('a',401))); t('stub',fn()=>Phar::createDefaultStub('a',"a\0"));
// a damaged entry
$b=phar(['a'=>['xyz',false]]); $x=substr($b,0,-28); $x=str_replace('xyz','xyy',$x); file_put_contents('c.phar',$x.hash('sha1',$x,true).pack('V',2).'GBMB');
t('crc',fn()=>[(new Phar('c.phar'))['a']->getContent()]); t('crc',fn()=>@file_get_contents('phar://c.phar/a'));
