<?php
// The descriptors proc_open() takes and refuses.
ob_start(fn ($out) => str_replace([__DIR__ . '/', sys_get_temp_dir()], ['', 'TMP'], $out));
function errs(){ foreach (stream_last_errors() as $e) echo "   [", $e->code->name, "|", $e->wrapperName, "|", $e->severity, "|", $e->terminating?'T':'-', "] ", $e->message, "\n"; stream_clear_errors(); }
$ctx = stream_context_create(['stream'=>['error_mode'=>StreamErrorMode::Silent,'error_store'=>StreamErrorStore::All]]);
function run($d,$cmd='echo hi',$cwd=null){ global $p; try{ $h=proc_open($cmd,$d,$p,$cwd); var_dump(is_resource($h)); if($h){ foreach($p??[] as $x) @fclose($x); proc_close($h);} }catch(Throwable $e){echo get_class($e),': ',$e->getMessage(),"\n";} errs(); }
foreach([["bogus\0x"],['file','/nonexist/x','r'],['file','','r'],['file','foo://x','r'],['file','php://temp','w'],['file','php://memory','w'],['file','data:,abc','r'],['file','/etc/hosts','q'],['file',"/a\0b",'r'],['file',1,2],['socket'],['null'],['redirect',9],['redirect'],['redirect','x'],['pipe'],['pipe',''],[],'str',null,5] as $d){ echo "== ",str_replace("\0",'\0',json_encode($d)),"\n"; run([1=>$d]); }
run([1=>['pipe','w']],'echo hi',"/a\0b"); run([1=>['pipe','w']],'echo hi','/nonexist'); run([1=>['pipe','w']],['/nonexist/bin']); 
foreach(['php://memory','php://temp','data:,abc'] as $u){ echo "== $u\n"; $f=fopen($u,'r+'); run([1=>$f]); if(is_resource($f)&&$u!=='data:,abc'){ rewind($f); var_dump(stream_get_contents($f)); } }
$f=fopen('php://temp','w+'); fwrite($f,"in\n"); rewind($f); run([0=>$f,1=>['file',sys_get_temp_dir().'/rhp_proc_descriptors','w']],'cat'); var_dump(file_get_contents(sys_get_temp_dir().'/rhp_proc_descriptors')); unlink(sys_get_temp_dir().'/rhp_proc_descriptors');
class U{public $context; function stream_open(){return true;} function stream_flush(){return true;} function stream_close(){} } stream_wrapper_register('uu','U');
run([1=>fopen('uu://x','r')]); run([1=>['file','uu://x','r']]);
$d=opendir('/'); run([1=>$d]);
