<?php
// The code and wrapper of a failed open's error.
$c=stream_context_create(['stream'=>['error_mode'=>StreamErrorMode::Silent]]);
foreach (['glob://*','phar://nope.phar/x','compress.zlib://nofile','foo://x','nofile','php://nope','data:bad','http://127.0.0.1:1/','ftp://127.0.0.1:1/x','zip://a#b','php://filter/read=x/resource=nofile'] as $u) { $r=@fopen($u,'r',false,$c); echo $u,"\n"; foreach (stream_last_errors() as $e) { echo "  ",$e->code->name," ",$e->wrapperName," ",$e->message,"\n"; } }
