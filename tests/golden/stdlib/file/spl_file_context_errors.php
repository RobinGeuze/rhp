<?php
// SplFileObject and openFile() honour the error options of their context.
ob_start(fn ($out) => str_replace([__DIR__ . '/', sys_get_temp_dir()], ['', 'TMP'], $out));
function errs(){ foreach (stream_last_errors() as $e) echo "   [", $e->code->name, "|", $e->wrapperName, "|", $e->severity, "|", $e->terminating?'T':'-', "] ", $e->message, "\n"; stream_clear_errors(); }
$ctx = stream_context_create(['stream'=>['error_mode'=>StreamErrorMode::Silent,'error_store'=>StreamErrorStore::All]]);
$ex=stream_context_create(['stream'=>['error_mode'=>StreamErrorMode::Exception,'error_store'=>StreamErrorStore::All]]);
$hd=stream_context_create(['stream'=>['error_mode'=>StreamErrorMode::Silent,'error_handler'=>function($e){foreach($e as $x) echo "H:", $x->code->name, " ", $x->message, "\n";}]]);
$er=stream_context_create(['stream'=>['error_mode'=>StreamErrorMode::Error]]);
foreach([null,$ctx,$ex,$hd,$er] as $c) foreach(['nope','foo://x','.','data:,x'] as $u) foreach([0,1] as $k){ echo "== $u $k\n"; try{ $o=$k? (new SplFileInfo($u))->openFile('r',false,$c) : new SplFileObject($u,'r',false,$c); echo get_class($o),"\n";}catch(Throwable $e){ echo get_class($e),' ',$e->getCode(),' ',$e->getMessage(),"\n"; if($e->getPrevious()) echo "prev ",get_class($e->getPrevious()),$e->getPrevious()->getMessage(),"\n"; } errs(); }
