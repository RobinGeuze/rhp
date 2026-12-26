<?php
// What a buildFromIterator() that fails leaves behind, and archives compressed
// as a whole.
umask(022);
$d = sys_get_temp_dir() . '/rhp_phar_failed_' . getmypid();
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
file_put_contents('F','content of F');
foreach(['tar','zip'] as $x){ echo "== $x\n"; $p=new PharData("a.$x"); $p['z']='zzz'; $p['ok2']='before'; $p['ok2']->setMetadata('M');
$t('fail',fn()=>$p->buildFromIterator(new ArrayIterator(['ok'=>'F','ok2'=>'F','no'=>'/nonexist'])));
$t('cnt',fn()=>[count($p),isset($p['ok']),$p['ok']->getSize(),$p['ok']->getCompressedSize(),$p['ok2']->getMetadata()]);
$t('content',fn()=>$p['ok']->getContent()); $t('content2',fn()=>$p['ok2']->getContent());
$t('phar',fn()=>file_get_contents("phar://a.$x/ok"));
$t('on disk',function()use($x){copy("a.$x","b.$x");return count(new PharData("b.$x"));});
$t('next',function()use($p){$p['n']='1';return [count($p),$p['ok']->getContent()];});
$t('del',function()use($p){unset($p['ok']);unset($p['ok2']);return count($p);});
$t('next',function()use($p){$p['n']='1';return count($p);});
$t('throw',fn()=>$p->buildFromIterator((function(){yield 'gg'=>'F';throw new Exception('no');})()));
$t('gg',fn()=>[isset($p['gg']),count($p),$p['gg']->getContent()]);
$t('next',function()use($p){$p['n2']='1';return count($p);});
}
foreach([1,2] as $k){ $q=new PharData('g.tar'); $q['a']='1'; $r=$q->compress(Phar::GZ); $t('gz',fn()=>[count($r),$r->isCompressed()]); $i=$r['a']; unset($r); $t('i',fn()=>$i->getContent()); unset($i);
 $t('again',fn()=>count($q->compress(Phar::GZ))); $t('open',fn()=>count(new PharData('g.tar.gz'))); $t('scan',fn()=>scandir('phar://g.tar.gz')); unlink('g.tar.gz'); $t('again',fn()=>count($q->compress(Phar::GZ)));$t('unl',fn()=>Phar::unlinkArchive('g.tar.gz'));$t('again',fn()=>count($q->compress(Phar::GZ))); @unlink('g.tar.gz'); try{Phar::unlinkArchive('g.tar.gz');}catch(Exception $e){echo "unl ",str_replace(getcwd(),'',$e->getMessage()),"\n";} }
