<?php
// Readers of a php:// stream.
// libxml2 2.9 and later releases word a failed load differently (the texts: tools/rhp-difftest/tests/libxml.rs).
set_error_handler(function ($n, $m) { echo "  [$n ", preg_replace('/failed to load external entity ("[^"]*")/', 'failed to load $1: No such file or directory', $m), "]\n"; return true; });
foreach (['php://memory','php://temp','php://temp/maxmemory:10','PHP://MEMORY','php://nope'] as $u) { echo "$u\n"; foreach(['file_get_contents','file','md5_file','hash_file','readfile','parse_ini_file','getimagesize','get_meta_tags','highlight_file','php_strip_whitespace','simplexml_load_file','copy','fopen','gzfile','sha1_file'] as $f) { echo $f,': '; try { $r=match($f){'hash_file'=>hash_file('md5',$u),'copy'=>copy($u,'/dev/null'),'fopen'=>get_resource_type(fopen($u,'r')?:STDIN),default=>$f($u)}; var_dump($r);} catch(Throwable $e){echo $e->getMessage(),"\n";} } }
