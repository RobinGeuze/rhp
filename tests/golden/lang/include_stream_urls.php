<?php
// include of stream URLs: what they open, their errors, and the _once names.
set_include_path('.');
chdir(sys_get_temp_dir()); @mkdir('rhp_inc1'); chdir('rhp_inc1');
file_put_contents('q.inc', '<?php echo "RAN ", basename(__FILE__), "\n"; return 5;');
set_error_handler(function($n,$m){echo "  [$m]\n"; return true;});
foreach (['php://filter/resource=q.inc','php://filter/read=string.toupper/resource=q.inc','php://memory','php://temp','php://output','php://nope','php://','php://filter/resource=php://memory','php://filter','php://input','php://stdin','php://fd/0','x://a','php://fd/99','PHP://memory','php://fd/a','php://temp/maxmemory:-1','php://filter/resource=nope','php://filter/resource=http://127.0.0.1:1/a','compress.zlib://q.inc','compress.zlib://nope','compress.bzip2://nope','phar://nope','glob://q*','foo://x','zip://a#b','ftp://127.0.0.1:1/a'] as $u) {
  foreach (['i','io','io'] as $k) { echo "$u $k\n";
  try { var_dump($k=='i' ? include $u : include_once $u);} catch (Throwable $e) { echo get_class($e), $e->getMessage(), "\n"; } }
}
$x = array_map('basename', get_included_files()); print_r($x);
foreach (['php://filter/resource=nope','foo://x'] as $u) try { require $u; } catch (Throwable $e) { echo $e->getMessage(), "\n"; }

unlink('q.inc'); chdir('..'); rmdir('rhp_inc1');
