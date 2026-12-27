<?php
// What every file function says about URLs of the phar, glob, zlib, data and
// php wrappers.
$dir = sys_get_temp_dir() . '/rhp_urls_' . getmypid();
mkdir($dir);
$dir = realpath($dir);
chdir($dir);
error_clear_last();
file_put_contents('bad.phar','<?php echo 1;'); file_put_contents('empty.phar',''); file_put_contents('ok.phar', base64_decode('PD9waHAgX19IQUxUX0NPTVBJTEVSKCk7ID8+DQpWAAAAAgAAABEAAAABAAAAAAAAAAAABQAAAGEudHh0BQAAADdDLWsFAAAAhqYQNqQBAAAAAAAABwAAAGQvYi50eHQBAAAAN0MtawEAAAD5775xpAEAAAAAAABoZWxsb2LhSHlJlIYDKfWyjckqr/eOLd9XWPSJEA2Ohw1dHCZyLgMAAABHQk1C'));
$c = stream_context_create(['stream'=>['error_mode'=>StreamErrorMode::Exception]]);
function s($m){ return str_replace($GLOBALS['dir'],'DIR',$m); }
set_error_handler(function($n,$m){ echo "  [$n ",s($m),"]\n"; return true; });
function t($n,$f){ echo " $n: "; try { $r=$f(); echo is_resource($r)?'res':s(json_encode($r)),"\n"; } catch (StreamException $e) { echo "\n"; foreach ($e->getErrors() as $x) echo '  ',$x->code->name,' ',$x->wrapperName,' ',s($x->message),"\n"; } catch (Throwable $e) { echo $e::class,s($e->getMessage()),"\n"; } }
foreach (['phar://n.phar/x','phar://n.phar','phar://','phar://x','phar://bad.phar/x','phar://empty.phar/x','phar://ok.phar','phar://ok.phar/','phar://ok.phar/nofile','phar://ok.phar/a.txt','phar://ok.phar/d','phar://ok.phar/d/','glob://x','glob://*.phar','compress.zlib://ok.phar','compress.zlib://nofile','data:,x','php://memory','compress.bzip2://nofile'] as $u) {
echo "== $u\n";
t('fopen',fn()=>fopen($u,'r',false,$c));
t('unlink',fn()=>unlink($u,$c)); t('mkdir',fn()=>mkdir($u,0777,false,$c)); t('mkdirR',fn()=>mkdir($u.'/1/2',0777,true,$c)); t('rmdir',fn()=>rmdir($u,$c)); t('rename',fn()=>rename($u,$u.'y',$c)); t('rename2',fn()=>rename($u,'plain',$c)); t('opendir',fn()=>opendir($u,$c)); t('opendir0',fn()=>opendir($u)); t('scandir',fn()=>scandir($u,0,$c)); t('scandir0',fn()=>scandir($u));t('dir',fn()=>dir($u,$c)); t('fgc',fn()=>file_get_contents($u,false,$c)); t('touch',fn()=>touch($u)); t('chmod',fn()=>chmod($u,0644));t('chown',fn()=>chown($u,1));
t('stat',fn()=>is_array(stat($u))); t('lstat',fn()=>is_array(lstat($u))); foreach(['file_exists','is_dir','is_file','is_link','is_writable','is_readable','is_executable','filesize','filetype','fileperms','readlink','realpath','linkinfo','disk_free_space'] as $g) t($g,fn()=>$g($u));
t('link',fn()=>link($u,'zz1')); t('symlink',fn()=>symlink('zz1',$u)); t('tempnam',fn()=>tempnam($u,'a')===false); t('copy',fn()=>copy($u,'zz2',$c)); t('copyto',fn()=>copy('bad.phar',$u,$c)); if (!str_starts_with($u, 'phar://ok.phar')) t('parse_ini',fn()=>parse_ini_file($u)); t('md5',fn()=>md5_file($u)); t('di',fn()=>new DirectoryIterator($u)); t('spl',fn()=>get_class(new SplFileObject($u))); t('glob',fn()=>glob($u));
@unlink('zz1');@unlink('zz2');@unlink('plain');
}
foreach (scandir('.') as $f) if ($f[0] !== '.') unlink("$dir/$f");
rmdir($dir);
