<?php
// Links, damaged archives, extractTo(), metadata and signatures with a key, and
// the texts of the phar:// wrapper about a tar.
umask(022);
$d = sys_get_temp_dir() . '/rhp_phardata_entries_' . getmypid();
mkdir($d);
chdir($d);
$real = realpath($d);
register_shutdown_function(function () use ($d) {
    exec('chmod -R u+w ' . escapeshellarg($d) . '; rm -rf ' . escapeshellarg($d));
});
ob_start(fn($s) => str_replace([$real, $d], 'DIR', $s));
function t($n,$f){ echo "== $n\n"; try{ echo json_encode($f(),JSON_UNESCAPED_SLASHES),"\n"; }catch(Throwable $e){ echo get_class($e),': ',$e->getMessage(),"\n"; } }
// (scandir() reports an errno left by an earlier call, not the same on every system.)
set_error_handler(function($n,$m){ $m=preg_replace('/^(scandir\(\): \(errno ).*/','$1N)',$m); echo "   [$n] $m\n"; return true; });
foreach(['data:,x','php://memory','php://temp'] as $u) foreach(['r','r+','w'] as $m) t("fstat $u $m",fn()=>sprintf('%o',fstat(fopen($u,$m))['mode']));
function hdr($n,$size,$type,$link='',$mode='0000644'){ $h=str_pad($n,100,"\0").str_pad($mode,8,"\0").str_repeat("\0",16).sprintf('%011o',$size)."\0".sprintf('%011o',1000)."\0".'        '.$type.str_pad($link,100,"\0")."ustar\0"."00"; $h=str_pad($h,512,"\0"); $s=0; for($i=0;$i<512;$i++)$s+=ord($h[$i]); return substr_replace($h,sprintf('%07o',$s)."\0",148,8); }
file_put_contents('l.tar',hdr('one',3,'0').str_pad('abc',512,"\0").hdr('ln',7,'2','one').hdr('hl',9,'1','one').hdr('bad',4,'2','nope').hdr('dir',0,'5','','0000755').str_repeat("\0",1024));
$p=new PharData('l.tar');
foreach(['one','ln','hl','bad','dir'] as $k){ t("link $k",fn()=>[$p[$k]->getSize(),$p[$k]->isLink(),$p[$k]->isFile(),$p[$k]->getType(),$p[$k]->getCompressedSize(),sprintf('%o',$p[$k]->getPerms())]); t("content $k",fn()=>$p[$k]->getContent()); t("url $k",fn()=>[file_get_contents("phar://l.tar/$k"),filesize("phar://l.tar/$k"),filetype("phar://l.tar/$k")]); }
t('extract links',function()use($p){ $p->extractTo('out'); $r=[]; foreach(glob('out/*') as $f)$r[$f]=is_file($f)?file_get_contents($f):'dir'; return $r;});
$p['new']='n'; t('after flush',fn()=>[filesize('l.tar'),$p['ln']->getSize()]);
unset($p);
$tar=file_get_contents('l.tar');
file_put_contents('t1.tar.gz',substr(gzencode($tar),0,60)); file_put_contents('t2.tar.gz',substr_replace(gzencode($tar),"\xff\xff\xff\xff",20,4)); file_put_contents('t3.tar.bz2',substr(bzcompress($tar),0,60)); file_put_contents('t4.tar.bz2',substr_replace(bzcompress($tar),"\xff\xff\xff\xff",20,4)); file_put_contents('t5.tar.gz',"\x1f\x8b\x08"); file_put_contents('t6.tar.bz2',"BZh"); file_put_contents('t7.tar.gz',gzencode($tar).'junk');
foreach(glob('t?.tar.*') as $f){ t("bad $f",fn()=>count(new PharData($f))); t("badurl $f",fn()=>file_get_contents("phar://$f/one")); t("badinfo $f",fn()=>new PharFileInfo("phar://$f/one")); }
$p=new PharData('e.tar'); $p['a/b']='1'; $p['c']='2'; $p->addEmptyDir('dd/ee');
mkdir('ro'); chmod('ro',0555); mkdir('ro2'); mkdir('ro2/a'); chmod('ro2/a',0555); mkdir('ro3'); touch('ro3/c'); chmod('ro3/c',0444); mkdir('ro4/c',0777,true); touch('ro5');mkdir('ro6'); touch('ro6/a');
foreach(['ro','ro2','ro3','ro4','ro5','ro6','ro/sub','n1/n2/','out2'] as $o) foreach([false,true] as $ow) t("extract $o ".json_encode($ow),fn()=>$p->extractTo($o,null,$ow));
foreach([['c'],'c','a/','a','zz',['c','zz'],[],[1],['c',[]],'dd','dd/ee','a/b'] as $i=>$fl) t("extract files ".json_encode($fl),function()use($p,$fl,$i){$r=$p->extractTo("f$i",$fl);$l=[];foreach(new RecursiveIteratorIterator(new RecursiveDirectoryIterator("f$i",4096),1) as $x)$l[]="$x"; sort($l);return $l;});
t('extract empty',fn()=>$p->extractTo(''));
t('iter',function()use($p){ return $p->buildFromIterator(new ArrayIterator(['it1'=>fopen('data:,it','r'),'it2'=>'l.tar','it3'=>fopen('l.tar','r')]));});
t('iter perms',fn()=>[sprintf('%o',$p['it1']->getPerms()),sprintf('%o',$p['it2']->getPerms()),sprintf('%o',$p['it3']->getPerms()),$p['it1']->getContent()]);
t('iter key',fn()=>$p->buildFromIterator(new ArrayIterator([fopen('data:,it','r')])));
t('iter base',fn()=>$p->buildFromIterator(new ArrayIterator([fopen('data:,it','r')]),'/tmp'));
$x=new PharData('emp.tar'); t('empty',fn()=>[count($x),file_exists('emp.tar')]); $x['q']='1'; unset($x['q']); t('emptied',fn()=>[count($x),file_exists('emp.tar'),@filesize('emp.tar')]);
$y=new PharData('emp2.tar'); $y2=new PharData('emp2.tar'); $y['q']=1; t('empty shared',fn()=>count($y2)); $y->setSignatureAlgorithm(2); t('sig shared',fn()=>$y2->getSignature()['hash_type']);
$s=new PharData('emp3.tar'); t('sig empty',function()use($s){$s->setSignatureAlgorithm(2); return [$s->getSignature(),file_exists('emp3.tar')];});
$kf=openssl_pkey_new(['private_key_bits'=>1024]); openssl_pkey_export($kf,$pem); file_put_contents('e.tar.pubkey',openssl_pkey_get_details($kf)['key']);
foreach([16,17,18] as $al) t("sign $al",function()use($p,$al,$pem){ $p->setSignatureAlgorithm($al,$pem); $s=$p->getSignature(); copy('e.tar',"k$al.tar"); copy('e.tar.pubkey',"k$al.tar.pubkey"); $q=new PharData("k$al.tar"); return [$s['hash_type'],strlen($s['hash']),$q->getSignature()===$s,count($q)];});
t('meta',function()use($p){ $p->setSignatureAlgorithm(1); $p->setMetadata(['a'=>1]); $r=[$p->hasMetadata(),$p->getMetadata(),count($p)]; copy('e.tar','m.tar'); $q=new PharData('m.tar'); $r[]=$q->getMetadata(); $r[]=count($q); $r[]=$p->delMetadata(); $r[]=$p->hasMetadata(); return $r;});
t('stat',function(){ clearstatcache(); return [sprintf('%o',fileperms('phar://l.tar/one')),is_writable('phar://l.tar/one'),sprintf('%o',fileperms('phar://l.tar/dir')),sprintf('%o',fileperms('phar://l.tar/'))]; });
t('dir',fn()=>mkdir('phar://l.tar/new2')); t('dir2',fn()=>rmdir('phar://l.tar/dir')); t('ren',fn()=>rename('phar://l.tar/one','phar://l.tar/two'));t('unl',fn()=>unlink('phar://l.tar/one'));
foreach(['phar://l.tar','phar://l.tar/','phar://l.tar/dir','phar://l.tar/zz','phar://l.tar//one','phar://l.tar///one','phar://l.tar/one?q','phar://l.tar/./one','phar://l.tar/dir/../one','phar://l.tar/a//b'] as $u) foreach(['file_get_contents','file_exists','parse_ini_file','highlight_file','is_dir','filesize','fileperms','scandir'] as $f) t("$f $u",fn()=>@$f($u)===false?(error_get_last()['message']??0):$f($u));
