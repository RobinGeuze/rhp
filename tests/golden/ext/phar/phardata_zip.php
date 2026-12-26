<?php
// PharData on zip archives: writing, compressing, metadata, conversion.
umask(022);
date_default_timezone_set("UTC");
$d = sys_get_temp_dir() . "/rhp_phardata_zip_" . getmypid();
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
$z=new PharData("$d/a.zip");
t('fmt',fn()=>[$z->isFileFormat(Phar::ZIP),$z->isFileFormat(Phar::TAR),$z->isFileFormat(Phar::PHAR)]);
t('fmt9',fn()=>$z->isFileFormat(9));
t('new',fn()=>[file_exists("$d/a.zip"),$z->isWritable(),$z->getAlias(),$z->getModified()]);
$z['a.txt']='hello hello hello hello';
$z->addFromString('dir/b.txt',str_repeat('b',100));
$z->addEmptyDir('e');
t('all',fn()=>[$z->getModified(),count($z),$z->getVersion(),$z->getStub(),$z->getSignature(),$z->isCompressed()]);
$i=$z['a.txt'];
$info=fn($i)=>[$i->isCompressed(),$i->isCompressed(Phar::GZ),$i->isCompressed(Phar::BZ2),$i->getCompressedSize()<=>$i->getSize(),$i->isCRCChecked(),$i->getPharFlags(),$i->getSize(),$i->hasMetadata()];
t('info',fn()=>[$info($i),$i->getCRC32()]);
t('gz',fn()=>[$i->compress(Phar::GZ),$info($i),$i->getContent()]);
t('bz',fn()=>[$i->compress(Phar::BZ2),$info($i),$i->getContent()]);
t('compress 5',fn()=>$i->compress(5));
t('decompress',fn()=>$i->decompress());
t('decompress dir',fn()=>$z['e']->decompress());
t('compress dir',fn()=>$z['e']->compress(Phar::GZ));
t('chmod',fn()=>$i->chmod(0600));
t('perms',fn()=>[decoct($i->getPerms()),decoct($z['a.txt']->getPerms())]);
t('chmod implied dir',fn()=>$z['dir']->chmod(0600));
t('setMetadata',fn()=>$i->setMetadata(['x'=>1]));
t('metadata',fn()=>[$i->hasMetadata(),$i->getMetadata(),$z['a.txt']->getMetadata()]);
t('metadata implied dir',fn()=>$z['dir']->setMetadata(1));
t('metadata implied dir',fn()=>$z['dir']->delMetadata());
t('metadata dir',fn()=>[$z['e']->setMetadata('E'),$z['e']->getMetadata()]);
t('metadata archive',fn()=>[$z->setMetadata('global'),$z->hasMetadata(),$z->getMetadata()]);
t('compressFiles',fn()=>$z->compressFiles(Phar::GZ));
t('compressFiles 7',fn()=>$z->compressFiles(7));
t('compressed',fn()=>[$info($z['a.txt']),$info($z['dir/b.txt'])]);
foreach ([['a.txt','c.txt'],['a.txt','c.txt'],['zz','c.txt'],['a.txt','c*d'],['.phar/x','c'],['a.txt','.phar/x'],["a\0",'b'],['a',"b\0"]] as $c) t('copy',fn()=>$z->copy(...$c));
t('copied',fn()=>[$z['c.txt']->getContent(),$z['c.txt']->getMetadata(),$info($z['c.txt'])]);
t('decompressFiles',fn()=>$z->decompressFiles());
t('delMetadata',fn()=>[$i->delMetadata(),$i->hasMetadata()]);
t('signature',fn()=>[$z->setSignatureAlgorithm(Phar::SHA256),$z->getSignature()['hash_type'],count($z)]);
t('setAlias',fn()=>$z->setAlias('x'));
t('setStub',fn()=>$z->setStub('x'));
t('setDefaultStub',fn()=>$z->setDefaultStub());
t('compress',fn()=>$z->compress(Phar::GZ));
t('decompress',fn()=>$z->decompress());
t('convertToExecutable',fn()=>$z->convertToExecutable());
t('convert with a directory',fn()=>$z->convertToData(Phar::TAR));
t('convert PHAR',fn()=>$z->convertToData(Phar::PHAR));
t('convert 9',fn()=>$z->convertToData(9));
t('convert ZIP GZ',fn()=>$z->convertToData(Phar::ZIP,Phar::GZ));
t('convert 77',fn()=>$z->convertToData(Phar::TAR,77));
t('buffer',fn()=>[$z->startBuffering(),$z->isBuffering()]);
$s=filesize("$d/a.zip"); $z['new']='1'; clearstatcache();
t('buffer',fn()=>[filesize("$d/a.zip")===$s,isset($z['new'])]);
t('buffer',fn()=>[$z->stopBuffering(),$z->isBuffering()]); clearstatcache();
t('buffer',fn()=>filesize("$d/a.zip")===$s);
t('extract',fn()=>[$z->extractTo("$d/out"),file_get_contents("$d/out/a.txt"),is_dir("$d/out/e")]);
t('extract',fn()=>$z->extractTo("$d/out"));
t('phar://',fn()=>[file_get_contents("phar://$d/a.zip/a.txt"),scandir("phar://$d/a.zip"),filesize("phar://$d/a.zip/dir/b.txt"),scandir("phar://$d/a.zip/dir")]);
t('PharFileInfo',function() use($d){ $p=new PharFileInfo("phar://$d/a.zip/a.txt"); return [$p->getContent(),$p->isCompressed(),$p->setMetadata('N'),$p->getMetadata()];});
t('unlink',fn()=>PharData::unlinkArchive("$d/a.zip"));
t('unlink',fn()=>PharData::unlinkArchive("$d/nope.zip"));
t('unlink',fn()=>PharData::unlinkArchive(""));
// without a directory a zip converts
$y=new PharData("$d/y.zip"); $y['a.txt']='hello hello hello hello'; $y['b']='B'; $y->setMetadata('ym'); $y['b']->setMetadata('bm'); $y->compressFiles(Phar::GZ);
t('to tar',fn()=>$y->convertToData(Phar::TAR)->getPath());
t('again',fn()=>$y->convertToData(Phar::TAR)->getPath());
t('named',fn()=>$y->convertToData(Phar::TAR,Phar::GZ,'.foo.tar.gz')->getPath());
t('named',fn()=>$y->convertToData(Phar::ZIP,null,'z.zip')->getPath());
t('bad',fn()=>$y->convertToData(Phar::TAR,Phar::GZ,'fo*o'));
t('bad',fn()=>$y->convertToData(Phar::TAR,Phar::GZ,'phar'));
// (php keeps the compression of a zip's entries in the tar it makes, and
// then fails to read them: open it anew)
copy("$d/y.tar","$d/t.tar"); $t=new PharData("$d/t.tar");
t('tar',fn()=>[count($t),$t->getMetadata(),$t['b']->getMetadata(),$t['a.txt']->hasMetadata(),$t['a.txt']->getContent()]);
t('tar metadata',fn()=>[$t['a.txt']->setMetadata([1]),$t['a.txt']->getMetadata(),count($t)]);
t('tar metadata',fn()=>[$t['a.txt']->delMetadata(),$t['a.txt']->hasMetadata(),count($t)]);
t('tar chmod',fn()=>[$t['a.txt']->chmod(0755),decoct($t['a.txt']->getPerms())]);
t('tar compress',fn()=>$t['a.txt']->compress(Phar::GZ));
t('tar compressFiles',fn()=>$t->compressFiles(Phar::GZ));
t('tar decompressFiles',fn()=>$t->decompressFiles());
t('tar setAlias',fn()=>$t->setAlias('q'));
t('tar setStub',fn()=>$t->setStub('q'));
t('tar gz',fn()=>[$t->compress(Phar::GZ)->getPath()]);
t('tar gz',fn()=>$t->compress(Phar::GZ));
t('tar 3',fn()=>$t->compress(3));
t('to zip',fn()=>$t->convertToData(Phar::ZIP,null,'k.zip')->getPath());
t('zip format',function() use($d){$q=new PharData("$d/q.tar",0,null,Phar::ZIP);$q['a']='x';return substr(file_get_contents("$d/q.tar"),0,2);});
t('static',fn()=>[Phar::apiVersion(),PharData::apiVersion(),Phar::getSupportedSignatures()]);
unset($y);
t('unlink',fn()=>[PharData::unlinkArchive("$d/y.zip"),file_exists("$d/y.zip")]);
// the bytes that were written, without the times (what zlib makes of a
// content depends on its version)
$b=''; foreach (['a.zip','t.k.zip','y.z.zip'] as $f) { $s=file_get_contents($f);
  $s=preg_replace_callback('~(PK\x03\x04.{6}|PK\x01\x02.{8}).{4}~s',fn($m)=>$m[1].'TIME',$s);
  t($f,fn()=>$f==='t.k.zip'?[strlen($s),md5($s)]:substr_count($s,'TIME')); }
