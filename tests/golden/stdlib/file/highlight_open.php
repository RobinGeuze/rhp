<?php
// highlight_file(), php_strip_whitespace() and parse_ini_file() open a file
// as include does.
$dir = sys_get_temp_dir() . '/rhp_hl_' . getmypid();
mkdir($dir);
$dir = realpath($dir);
chdir($dir);
 file_put_contents('h.txt','<?php echo 1; // x'); @mkdir('hd');
set_error_handler(function($n,$m){ echo "  [$n ",str_replace($GLOBALS['dir'],'DIR',$m),"]\n"; return true; });
foreach (['h.txt','nofile','http://localhost:1/x','ftp://localhost:1/x','data:,<?php echo 2;','data:text/plain;base64,PD9waHAgZWNobyAyOw','php://filter/resource=h.txt','php://filter/resource=data:,x','php://stdin','php://input','php://fd/0','php://output','php://memory','compress.zlib://h.txt','compress.zlib://data:,x','glob://*','foo://x','file://h.txt'] as $u) { echo "$u\n"; foreach (['highlight_file','php_strip_whitespace','parse_ini_file'] as $f) { echo " $f: "; try { var_dump($f($u, true)); } catch (Throwable $e) { echo $e->getMessage(),"\n"; } } }
set_error_handler(function($n,$m){ throw new Exception(str_replace($GLOBALS['dir'],'DIR',$m)); });
foreach (['nofile','data:,x','php://stdin'] as $u) foreach (['highlight_file','php_strip_whitespace'] as $f) try { var_dump($f($u)); } catch (Throwable $e) { do echo get_class($e),$e->getMessage(),"\n"; while($e=$e->getPrevious()); }
restore_error_handler(); set_include_path($dir.'/hd'); file_put_contents('hd/inc','<?php 5;'); chdir('/'); var_dump(php_strip_whitespace('inc')); var_dump(tmpfile());
unlink($dir.'/hd/inc'); unlink($dir.'/h.txt'); rmdir($dir.'/hd');
rmdir($dir);
