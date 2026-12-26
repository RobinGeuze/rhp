<?php
// copy() with data:, php:// and filter URLs, and what it reports.
ob_start(fn ($out) => str_replace([__DIR__ . '/', sys_get_temp_dir()], ['', 'TMP'], $out));
function errs(){ foreach (stream_last_errors() as $e) echo "   [", $e->code->name, "|", $e->wrapperName, "|", $e->severity, "|", $e->terminating?'T':'-', "] ", $e->message, "\n"; stream_clear_errors(); }
// (a gzip header names the system it was made on)
function contents(){ $s = @file_get_contents('o'); if (strncmp((string)$s, "\x1f\x8b", 2) === 0) $s[9] = "\x03"; return $s; }
$ctx = stream_context_create(['stream'=>['error_mode'=>StreamErrorMode::Silent,'error_store'=>StreamErrorStore::All]]);
$t=sys_get_temp_dir().'/rhp_copy_wrappers'; @mkdir($t); chdir($t); file_put_contents('src',"Hello\n");
$cases=[['data:,hello','o'],['data:text/plain;base64,aGVsbG8=','o'],['php://memory','o'],['src','php://output'],['src','php://memory'],
['src','php://filter/write=string.toupper/resource=o'],['php://filter/read=string.rot13/resource=src','o'],['src','data:,x'],['nope','o'],['data:bad','o'],['src','no/dir/o'],['.','o'],['src','.'],['src','src'],['src','foo://x'],['foo://x','o'],['src','http://127.0.0.1:1/'],['glob://*','o'],['','o'],['src',''],['php://nope','o'],['src','php://input'],['compress.zlib://src','o'],['src','compress.zlib://o']];
foreach($cases as [$a,$b]){ @unlink('o'); echo "== $a -> $b\n"; try{ var_dump(copy($a,$b)); }catch(Error $e){echo $e->getMessage(),"\n"; continue;} var_dump(contents()); @unlink('o'); if(!preg_match('~^(data:,|http)~',$b)) { var_dump(copy($a,$b,$ctx)); errs(); } }
foreach(scandir('.') as $f) if($f[0]!='.') unlink($f); chdir('..'); rmdir($t);
