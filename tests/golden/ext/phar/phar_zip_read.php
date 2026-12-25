<?php
// Reading damaged and foreign zip archives, and what new Phar() does with an
// executable tar and zip.
umask(022);
date_default_timezone_set("UTC");
$d = sys_get_temp_dir() . "/rhp_phar_zip_read_" . getmypid();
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
// a zip of [name, contents, method, extra, comment]
function zip(array $files, string $comment='', array $o=[]): string {
  $l=$c=''; $n=0;
  foreach ($files as [$name,$data,$m,$extra,$note]) {
    $raw=$m===8?gzdeflate($data):($m===12?bzcompress($data):$data); $crc=($o['crc']??0)^crc32($data);
    $at=strlen($l); $lcrc=($o['lcrc']??0)^$crc;
    $l.="PK\3\4".pack('vvvvvVVVvv',20,$o['lflags']??0,$m,0,33,$lcrc,strlen($raw),strlen($data),strlen($name)+($o['llen']??0),0).$name.$raw;
    if (isset($o['desc'])) $l.=$o['desc'].pack('VVV',$crc,strlen($raw),strlen($data)).'    ';
    $c.=($o['magic']??"PK\1\2").pack('vvvvvvVVVvvvvvVV',20,20,$o['flags']??0,$m,0,33,$crc,strlen($raw),strlen($data),strlen($name),strlen($extra),strlen($note),0,0,0,$at).$name.$extra.$note; $n++;
  }
  return $l.$c."PK\5\6".pack('vvvvVVv',$o['disk']??0,0,$n,$n+($o['more']??0),strlen($c),strlen($l)+($o['off']??0),strlen($comment)).$comment;
}
$n=0;
// (A zip's own dates are in the time zone of the machine.)
$when=fn(int $t)=>abs($t-315532800)<=86400?'1980-01-01':$t;
$try=function(string $what, string $zip) use(&$n,$when) { $f='t'.++$n.'.zip'; file_put_contents($f,$zip);
  t($what,function() use($f,$when){ $p=new PharData($f); $r=[]; foreach($p as $k=>$e) $r[basename($k)]=$e->isDir()?'dir':[$e->getContent(),isset($p['.phar/stub.php'])||count($p)>1?0:decoct($e->getPerms()),$when($e->getMTime()),$e->isCompressed()]; return [count($p),$p->hasMetadata()?$p->getMetadata():null,$r]; });
  t('  phar://',fn()=>@file_get_contents("phar://$f/a")); if(error_get_last()) echo '  ',error_get_last()['message'],"\n"; error_clear_last(); };
$a=['a','hello hello hello',8,'','']; $s=['a','hello',0,'',''];
$try('deflate',zip([$a])); $try('stored',zip([$s])); $try('bzip2',zip([['a','hello hello hello',12,'','']]));
$try('directories',zip([['d/','',0,'',''],['d/x','x',0,'',''],$s]));
$try('comment',zip([$s],serialize('c')));
$try('time and mode',zip([['a','x',0,"UT\5\0\1".pack('V',86400).'nu'.pack('vVvVvv',14,0,0600,0,0,0),'']]));
$try('mode without crc',zip([['a','x',0,'nu'.pack('vVvVvv',10,0,0640,0,0,0),'']]));
$try('bad extra',zip([['a','x',0,"xx\xff\0",'']]));
$try('metadata',zip([['a','x',0,'',serialize([1])]]));
foreach ([1,3,6,7,9,10,14,18,19,97,98,55] as $m) $try("method $m",zip([['a','x',$m,'','']]));
$try('encrypted',zip([$s],'',['flags'=>1])); $try('magic',zip([$s],'',['magic'=>'PKxx']));
$try('split',zip([$s],'',['disk'=>1])); $try('count',zip([$s],'',['more'=>1]));
$try('offset',zip([$s],'',['off'=>10000])); $try('empty name',zip([['','x',0,'','']]));
$try('no end',substr(zip([$s]),0,-3)); $try('crc',zip([$s],'',['crc'=>1])); $try('crc deflate',zip([$a],'',['crc'=>1]));
$try('local crc',zip([$s],'',['lcrc'=>1])); $try('local name',zip([$s],'',['llen'=>1]));
$try('descriptor',zip([$a],'',['lflags'=>8,'desc'=>"PK\7\x08"])); $try('old descriptor',zip([$a],'',['lflags'=>8,'desc'=>'']));
$try('bad alias',zip([['.phar/alias.txt','a/b',0,'','']])); $try('empty alias',zip([['.phar/alias.txt','',0,'','']]));
$try('bad signature',zip([$s,['.phar/signature.bin',pack('VV',3,32).str_repeat('x',32),0,'','']]));
$sig=function(array $f,string $c=''){ $z=zip($f); $end=strlen($z)-22; $dir=unpack('V',substr($z,-6,4))[1];
  $h=hash('sha256',$z===''?'':substr($z,0,$end).$c,true); return zip([...$f,['.phar/signature.bin',pack('VV',3,32).$h,0,'','']],$c); };
$try('signature',$sig([$s],serialize('c')));
$stub=['.phar/stub.php',"<?php echo 'stub ',basename(__FILE__),\"\\n\"; __HALT_COMPILER(); ?>\r\n",0,'',''];
$try('stub',$sig([$s,$stub]));
$exe=function($f){ $p=new Phar($f); return [$p->getStub(),$p->getAlias(),count($p),$p->getVersion(),$p->isFileFormat(Phar::ZIP),$p->isFileFormat(Phar::TAR),$p->isFileFormat(Phar::PHAR),$p->getSignature()['hash_type']??null,$p->getMetadata(),$p['a']->getContent(),$p['a']->isCRCChecked(),array_map(fn($e)=>$e->getFilename(),iterator_to_array($p,false)),$p->extractTo('x'.$f),scandir('x'.$f)]; };
file_put_contents('e.phar.zip',$sig([$s,['.phar/alias.txt','ali',0,'',''],$stub],serialize('m')));
t('Phar zip',fn()=>$exe('e.phar.zip')); t('alias',fn()=>file_get_contents('phar://ali/a'));
t('PharData',fn()=>new PharData('e.phar.zip'));
file_put_contents('n.phar.zip',zip([$s])); t('no stub',fn()=>new Phar('n.phar.zip'));
t('format 9',fn()=>(new Phar('e.phar.zip'))->isFileFormat(9));
t('to data',fn()=>[(new Phar('e.phar.zip'))->convertToData()->getPath(),count(new PharData('e.zip'))]);
