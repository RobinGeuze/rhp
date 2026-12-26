<?php
// A PharFileInfo is the archive's own entry: it follows what happens to it, also
// once it was deleted; and phar:// sees what is still buffered.
umask(022);
$d = sys_get_temp_dir() . '/rhp_phar_live_' . getmypid();
mkdir($d);
chdir($d);
$real = realpath($d);
register_shutdown_function(function () use ($d) { exec('rm -rf ' . escapeshellarg($d)); });
ob_start(fn($s) => str_replace([$real, $d], 'DIR', $s));
set_error_handler(function ($n, $m) { echo "[$n] $m\n"; return true; });
$t = function ($n, $f) {
    echo "-- $n: ";
    try {
        echo json_encode($f(), JSON_UNESCAPED_SLASHES), "\n";
    } catch (Throwable $e) {
        echo get_class($e), ': ', $e->getMessage(), "\n";
    }
};
foreach(['tar','zip'] as $x){ echo "== $x\n"; $p=new PharData("a.$x"); $p['a']='AAAA';$p['b']='BBBB';$p['c']='CCCC';$p['d/e/f']='F';$p->addEmptyDir('emp');
$i=$p['b'];
$t('crc',fn()=>[$x==='tar'?$i->getCRC32()===octdec(trim(substr(file_get_contents('a.tar'),1024+148,8),"\0 ")):$i->getCRC32(),$i->getCompressedSize(),$i->isCRCChecked(),$i->getPharFlags()]);
$q=function($n)use($p,&$i,$t){ $t($n,fn()=>[count($p),isset($p['b']),$i->getContent(),$i->getSize(),$i->isCompressed(),$i->getCompressedSize(),$i->isDir(),$i->isFile(),decoct($i->getPerms()),$i->hasMetadata()]);};
$q('live'); $p->delete('b'); $q('deleted');
$t('chmod',fn()=>$i->chmod(0600)); $t('meta',fn()=>$i->setMetadata(1)); $t('getm',fn()=>$i->getMetadata()); $t('delm',fn()=>$i->delMetadata());
$t('gz',fn()=>$i->compress(Phar::GZ)); $t('un',fn()=>$i->decompress());
$t('del again',fn()=>$p->delete('b'));
$t('isset',fn()=>isset($p['b']));
$t('list',function()use($p){foreach($p as $k=>$v)echo basename($k),' ';});
$t('ext',fn()=>$p->extractTo("o$x")); echo implode(' ',scandir("o$x")),"\n";
$t('copy',fn()=>$p->copy('a','b')); $q('after copy');
$t('again',function()use($p){$p['b']='newB';return $p['b']->getContent();}); $q('again');
$t('conv',function()use($p,$x){$c=$p->convertToData($x=='tar'?Phar::ZIP:Phar::TAR,Phar::NONE,"conv.$x"=="conv.tar"?'c.zip':'c.tar');return count($c);});
unset($i); $t('count',fn()=>count($p)); $p['z']='1'; $t('count',fn()=>count($p));
$i=$p['a']; $p->startBuffering(); $p['a']='changed'; $t('buf',fn()=>[$i->getContent(),$i->getSize(),$i->getCompressedSize(),$i->isCRCChecked(),file_get_contents("phar://a.$x/a")]);
$p['nn']='n'; $t('nn',fn()=>[file_get_contents("phar://a.$x/nn"),scandir("phar://a.$x"),is_file("phar://a.$x/nn"),$x==='tar'||$p['nn']->getCRC32()]); $p->delete('c'); $t('c',fn()=>[file_exists("phar://a.$x/c"),count($p)]);
$t('gz',fn()=>[$i->compress(Phar::GZ),$i->isCompressed(),$i->getCompressedSize(),$i->getContent()]);
$p->stopBuffering(); $t('stop',fn()=>[$i->isCompressed(),$i->getCompressedSize(),$i->getContent(),count($p)]);
$t('dir',fn()=>[$p['d']->isDir(),$p['d']->getPathname(),isset($p['d/']),isset($p['d'])]);
$t('chmod dir',fn()=>$p['d']->chmod(1));
$p['m']='m';$j=$p['m'];$j->setMetadata(['x'=>1]);$p['m']='mm';$t('m',fn()=>[$j->getMetadata(),$p['m']->getMetadata()]);
$p->addFromString('emp2/','x');$t('e',fn()=>[$p['emp2']->isDir()]);
$p->delete('d/e/f');$t('vd',fn()=>[isset($p['d']),isset($p['d/e'])]);$t('vd2',function()use($p){foreach($p as $k=>$v)echo basename($k),' ';});
unset($p,$i,$j); $p=new PharData("a.$x");$t('vd',fn()=>[isset($p['d']),isset($p['d/e']),count($p)]);
}
