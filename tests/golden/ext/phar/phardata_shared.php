<?php
// Two PharData of one file have one state; how entries are named, what mode a
// stream's entry gets, and setSignatureAlgorithm().
umask(022);
$d = sys_get_temp_dir() . '/rhp_phardata_shared_' . getmypid();
mkdir($d);
chdir($d);
$real = realpath($d);
register_shutdown_function(function () use ($d) {
    exec('chmod -R u+w ' . escapeshellarg($d) . '; rm -rf ' . escapeshellarg($d));
});
// (The length of a string with a path in it is the machine's.)
ob_start(fn($s) => preg_replace('/string\(\d+\)(?= "[^"\n]*DIR)/', 'string(N)', str_replace([$real, $d], 'DIR', $s)));
function t($n,$f){ echo "== $n\n"; try{ var_dump($f()); }catch(Throwable $e){ echo get_class($e),': ',$e->getMessage(),"\n"; } }
set_error_handler(function($n,$m){ echo "   [$n] $m\n"; return true; });
$a=new PharData('a.tar'); $a['one']='1'; $a->addFromString('dir/two','22');
$b=new PharData('a.tar');
t('count',fn()=>[count($a),count($b)]);
$b['three']='333';
t('shared',fn()=>[count($a),isset($a['three']),$a['three']->getContent()]);
t('unset',function()use($a,$b){unset($a['one']);return [isset($b['one']),count($b)];});
t('new after ext change',function(){ $x=new PharData('b.tar');$x['q']='q';unset($x); copy('a.tar','b.tar'); $y=new PharData('b.tar'); return [count($y),isset($y['q'])];});
t('deleted',function(){ $x=new PharData('c.tar');$x['q']='q'; unlink('c.tar'); $y=new PharData('c.tar'); return [count($y),isset($y['q']),file_exists('c.tar')];});
t('deleted2',function(){ $x=new PharData('c2.tar');$x['q']='q'; unset($x); unlink('c2.tar'); $y=new PharData('c2.tar'); return [count($y),isset($y['q'])];});
t('meta',function()use($a,$b){$a->setMetadata(['m'=>1]);return [$b->hasMetadata(),$b->getMetadata()];});
t('/one',fn()=>[isset($a['/three']),isset($a['three?q']),isset($a['?']),isset($a['/']),isset($a['dir']),isset($a['dir/'])]);
foreach(['/three','three?q','/three?q','?','/','dir','dir/','/dir/','/dir/two','dir//two','three/','./three','a?b/c'] as $k){ t("get $k",fn()=>[$a[$k]->getPathname(),$a[$k]->getFilename(),$a[$k]->isDir()]); t("isset $k",fn()=>isset($a[$k])); }
foreach(['/n1','n2?q','n3/','/n4/x?y'] as $k){ t("set $k",function()use($a,$k){$a[$k]='v';$r=[];foreach(new RecursiveIteratorIterator($a) as $f)$r[]=$f->getPathname();sort($r);return array_map(fn($x)=>substr($x,strpos($x,'a.tar')),$r);}); }
foreach(['/n1','n2?q','zzz','/dir/two'] as $k) { t("unset $k",function()use($a,$k){unset($a[$k]);return count($a);}); t("delete $k",fn()=>$a->delete($k)); }
t('res data',function()use($a){ $f=fopen('data:,xyz','r'); $a['fromdata']=$f; $m=fopen('php://memory','w+');fwrite($m,'mem');rewind($m);$a['frommem']=$m; $t=fopen('php://temp','w+');fwrite($t,'tmp');rewind($t);$a['fromtmp']=$t; $a->addFile('data:,add','added'); $a['str']='s';
 return array_map(fn($k)=>sprintf('%o',$a[$k]->getPerms()).$a[$k]->getContent(),['fromdata','frommem','fromtmp','added','str']);});
t('res pos',function()use($a){ $m=fopen('php://memory','w+');fwrite($m,'mem1234');fseek($m,3);$a['pos']=$m; return [$a['pos']->getContent(),ftell($m)];});
t('file',function()use($a){ file_put_contents('f.txt','ff'); chmod('f.txt',0640); $m=fopen('f.txt','r');$a['ff']=$m; $a->addFile('f.txt');$a->addFile('f.txt','/lead'); return [sprintf('%o',$a['ff']->getPerms()),sprintf('%o',$a['f.txt']->getPerms()),isset($a['lead'])];});
t('iter',function()use($a){ return array_keys($a->buildFromIterator(new ArrayIterator(['it1'=>fopen('data:,it','r'),'it2'=>'f.txt'])));});
t('iterperm',fn()=>[sprintf('%o',$a['it1']->getPerms())]);
foreach([1,2,3,4,16,0,5,17,18,19] as $al) foreach([null,'k'] as $k) t("sig $al ".json_encode($k),function()use($a,$al,$k){ $r=$a->setSignatureAlgorithm($al,$k); return [$r,$a->getSignature()['hash_type'],strlen($a->getSignature()['hash'])];});
t('sigfile',function(){ $y=file_get_contents('a.tar'); return strpos($y,'.phar/signature.bin'); });
t('sig new',function(){ $z=new PharData('s.tar'); $z->setSignatureAlgorithm(Phar::SHA512); $r=[$z->getSignature(),file_exists('s.tar')]; $z['x']='y'; $r[]=$z->getSignature()['hash_type'];$r[]=filesize('s.tar'); return $r;});
t('sig none',fn()=>(new PharData('c.tar'))->getSignature());
t('sig args',fn()=>(new PharData('c.tar'))->setSignatureAlgorithm());
t('sig args2',fn()=>(new PharData('c.tar'))->setSignatureAlgorithm('x'));
