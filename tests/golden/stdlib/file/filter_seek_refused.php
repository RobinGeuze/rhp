<?php
// Seeks that a filter refuses, on streams that can and cannot seek.
class NS extends php_user_filter { public function filter($in,$out,&$c,bool $closing): int { while($b=stream_bucket_make_writeable($in)){ $c+=$b->datalen; stream_bucket_append($out,$b);} return PSFS_PASS_ON; } public function seek(int $o,int $w,int $c): bool { return false; } }
stream_filter_register('ns','NS');
set_error_handler(function($n,$m){ echo "  [$n $m]\n"; return true; });
$p=popen('echo abc','r'); stream_filter_append($p,'ns',STREAM_FILTER_READ); var_dump(fseek($p,1), rewind($p), fseek($p,1,SEEK_CUR));
[$a, $b]=stream_socket_pair(STREAM_PF_UNIX,STREAM_SOCK_STREAM,0); stream_filter_append($a,'zlib.deflate'); var_dump(fseek($a,1),rewind($a)); fclose($a); fclose($b);
$f=tmpfile(); fwrite($f,'0123456789'); rewind($f); stream_filter_append($f,'ns',STREAM_FILTER_READ); var_dump(fread($f,2), fseek($f,1), rewind($f), ftell($f), fseek($f,0,SEEK_END), fread($f,3));
$f=tmpfile(); fwrite($f,'0123456789'); rewind($f); stream_filter_append($f,'string.rot13',STREAM_FILTER_READ); var_dump(fread($f,2), fseek($f,5), rewind($f), ftell($f), fread($f,3));
$f=tmpfile(); fwrite($f,'0123456789'); rewind($f); stream_filter_append($f,'convert.base64-encode',STREAM_FILTER_READ); var_dump(fread($f,2), fseek($f,5), rewind($f), ftell($f), fread($f,3));
// (Not php://stdin: /dev/null can seek on Linux and cannot on macOS.)
$q=sys_get_temp_dir().'/rhp_filter_seek.fifo'; posix_mkfifo($q,0600); $w=fopen($q,'r+');
$z=fopen("php://filter/read=ns/resource=$q",'r'); var_dump(fseek($z,1)); unlink($q);
