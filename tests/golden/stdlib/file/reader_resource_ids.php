<?php
// The resource ids each reader uses.
$dir = sys_get_temp_dir() . '/rhp_ids_' . getmypid();
mkdir($dir);
$dir = realpath($dir);
chdir($dir);
 file_put_contents('h.txt','<?php echo 1; // x'); @mkdir('hd');
foreach (['h.txt','hd','nofile','http://localhost:1/x','data:,<?php echo 2;','data:text/plain;base64,PD9waHAgZWNobyAyOw','php://filter/resource=h.txt','php://filter/resource=nofile','php://filter/resource=data:,x','php://input','php://output','php://memory','php://temp','compress.zlib://h.txt','compress.zlib://nofile','glob://*','foo://x'] as $u) { echo "$u"; foreach (['highlight_file','php_strip_whitespace','parse_ini_file','file','readfile','file_get_contents','md5_file','hash_file','getimagesize','fopen','copy'] as $f) { ob_start(); $a=(int)tmpfile(); if ($f=='hash_file') @hash_file('md5',$u); elseif($f=='copy') @copy($u,'zz'); elseif($f=='fopen') @fopen($u,'r'); else @$f($u); $b=(int)tmpfile(); ob_end_clean(); echo " $f ",$b-$a; } echo "\n"; }
unlink('h.txt'); unlink('zz'); rmdir('hd'); rmdir($dir);
