<?php
// include through compress.*, zip:// and php://filter; URLs under them stay refused.
set_include_path('.');
chdir(sys_get_temp_dir()); @mkdir('rhp_inc2'); chdir('rhp_inc2');
set_error_handler(function($n,$m){echo "  [$m]\n"; return true;});
$code='<?php echo "RAN ", basename(__FILE__), " ", basename(__DIR__), "\n"; return 5;';
file_put_contents('a.php',$code); file_put_contents('a.gz',gzencode($code)); file_put_contents('a.bz2',bzcompress($code)); $z=new ZipArchive; $z->open('a.zip',ZipArchive::CREATE); $z->addFromString('f.php',$code); $z->close();
$b=base64_encode($code);
foreach (['compress.zlib://a.gz','compress.bzip2://a.bz2','zip://a.zip#f.php','php://filter/read=convert.base64-encode/resource=a.php','php://filter/read=zlib.inflate/resource=a.php','php://filter/resource=compress.zlib://a.gz','compress.zlib://php://filter/read=string.rot13/resource=a.gz',"data:,$code","data:text/plain;base64,$b","php://filter/resource=data:text/plain;base64,$b","compress.zlib://data:,$code","compress.zlib://compress.zlib://data:,$code","compress.bzip2://data:,$code","COMPRESS.ZLIB://data:,$code","php://filter/read=string.toupper/resource=compress.zlib://data:,$code","compress.zlib://php://filter/read=string.toupper/resource=data:,$code",'compress.zlib://php://stdin','compress.zlib://php://memory','compress.zlib://http://127.0.0.1:1/','http://127.0.0.1:1/','HTTP://127.0.0.1:1/','https://127.0.0.1:1/','php://filter/resource=.','compress.zlib://.','compress.bzip2://.','zip://a.zip#nope','DATA:,x'] as $u) {
  foreach (['i','io','io'] as $k) { echo substr($u,0,60)," $k\n";
  try { var_dump($k=='i' ? include $u : include_once $u);} catch (Throwable $e) { echo get_class($e), $e->getMessage(), "\n"; } }
}
print_r(array_map('basename', get_included_files()));
foreach (glob('*') as $x) unlink($x); chdir('..'); rmdir('rhp_inc2');
