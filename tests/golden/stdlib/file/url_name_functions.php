<?php
// unlink(), mkdir(), rename(), touch() and the like never take a URL for
// the name of a local file.
ob_start(fn ($out) => str_replace([__DIR__ . '/', sys_get_temp_dir()], ['', 'TMP'], $out));
function errs(){ foreach (stream_last_errors() as $e) echo "   [", $e->code->name, "|", $e->wrapperName, "|", $e->severity, "|", $e->terminating?'T':'-', "] ", $e->message, "\n"; stream_clear_errors(); }
$ctx = stream_context_create(['stream'=>['error_mode'=>StreamErrorMode::Silent,'error_store'=>StreamErrorStore::All]]);
chdir(sys_get_temp_dir()); @mkdir('rhp_url_names'); chdir('rhp_url_names'); touch('real');
foreach(['data:x','data:,x','php://memory','http://127.0.0.1:1/x','foo://bar','glob://x','file://host/x','ftp://','','a/b/c'] as $u){
 echo "== $u\n";
 if ($u!=='ftp://') foreach(['unlink','rmdir','mkdir'] as $f){ echo "$f "; var_dump($f($u)); if($f=='mkdir') var_dump(mkdir($u,0777,true)); if($f=='unlink') var_dump($f($u,$ctx)); else if($f=='rmdir') var_dump($f($u,$ctx)); else var_dump(mkdir($u,0777,false,$ctx)); errs();}
 if ($u!=='ftp://') { echo "rename "; var_dump(rename($u,'zz')); var_dump(rename('real',$u)); var_dump(rename($u,$u)); var_dump(rename('real',$u,$ctx)); errs(); touch('real');}
 if ($u!=='ftp://' ) foreach(['touch','chmod','chown','chgrp'] as $f){ echo "$f "; try { var_dump($f=='touch'?touch($u):$f($u,$f=='chmod'?0644:'nosuch')); } catch(Error $e){echo $e->getMessage(),"\n";} errs(); }
}
print_r(array_values(array_diff(scandir('.'),['.','..'])));
function rr($d){ foreach(array_diff(scandir($d),['.','..']) as $f){ $p="$d/$f"; is_dir($p)?rr($p):unlink($p);} rmdir($d);} chdir('..'); rr('rhp_url_names');
