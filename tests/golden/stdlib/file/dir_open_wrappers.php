<?php
// What opendir(), dir() and scandir() say of a path they cannot open.
ob_start(fn ($out) => str_replace([__DIR__ . '/', sys_get_temp_dir()], ['', 'TMP'], $out));
function errs(){ foreach (stream_last_errors() as $e) echo "   [", $e->code->name, "|", $e->wrapperName, "|", $e->severity, "|", $e->terminating?'T':'-', "] ", $e->message, "\n"; stream_clear_errors(); }
$ctx = stream_context_create(['stream'=>['error_mode'=>StreamErrorMode::Silent,'error_store'=>StreamErrorStore::All]]);
function go($f,$u,...$x){ echo "$f $u: "; try{ var_dump($f($u,...$x)); }catch(Error $x){echo $x->getMessage(),"\n";} }
// (a warning's errno where no system call failed is what php's start left)
foreach(['nope','file://host/x',__FILE__] as $u){ go('scandir',$u); go('opendir',$u); go('dir',$u); go('opendir',$u,$ctx); errs(); go('scandir',$u,0,$ctx); errs(); }
foreach(['foo://x','http://127.0.0.1/','php://memory','data:,x',''] as $u){ go('opendir',$u); if($u!=='') go('dir',$u); go('opendir',$u,$ctx); errs(); }
class D{public $context; function dir_opendir(){return false;}} stream_wrapper_register('dd','D'); go('opendir','dd://x'); go('opendir','dd://x',$ctx); errs();
class D2{public $context;} stream_wrapper_register('d2','D2'); go('opendir','d2://x'); go('dir','d2://x');
class D3{public $context; function dir_opendir(){throw new Exception('boo');}} stream_wrapper_register('d3','D3'); try{ opendir('d3://x'); }catch(Exception $e){echo $e->getMessage(),"\n";} try{ scandir('d3://x'); }catch(Exception $e){echo $e->getMessage(),"\n";}
