<?php
// A write to a pipe nobody reads, or to one opened for reading, is a notice.
ob_start(fn ($out) => str_replace([__DIR__ . '/', sys_get_temp_dir()], ['', 'TMP'], $out));
function errs(){ foreach (stream_last_errors() as $e) echo "   [", $e->code->name, "|", $e->wrapperName, "|", $e->severity, "|", $e->terminating?'T':'-', "] ", $e->message, "\n"; stream_clear_errors(); }
$ctx = stream_context_create(['stream'=>['error_mode'=>StreamErrorMode::Silent,'error_store'=>StreamErrorStore::All]]);
$r=popen('exit 3','r'); var_dump(fwrite($r,'x')); errs(); pclose($r);
$h=proc_open('exit 0',[['pipe','r'],['pipe','w']],$p); var_dump(fgets($p[1])); // (its end: the child is gone)
var_dump(fwrite($p[0],'hello')); errs(); var_dump(fwrite($p[0],str_repeat('x',100000)), fwrite($p[1],'z'), fwrite($p[0],''), fputcsv($p[0],[1,2]));
var_dump(stream_copy_to_stream(fopen(__FILE__,'r'),$p[0])); proc_close($h);
$c=stream_context_create(['stream'=>['error_mode'=>StreamErrorMode::Exception]]);
$d=sys_get_temp_dir().'/rhp_dir_read'; mkdir($d); $f=fopen($d,'r'); var_dump(fread($f,10)); fclose($f); rmdir($d);
var_dump(fopen('foo://x','r'), @fopen('data:x','r')); errs();
