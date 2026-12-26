<?php
// data: is a URL wrapper: every way to open one is refused with allow_url_fopen=0.
// libxml2 2.9 and later releases word a failed load differently (the texts: tools/rhp-difftest/tests/libxml.rs).
set_error_handler(function($n,$m){echo "  [$n ", preg_replace('/failed to load external entity ("[^"]*")/', 'failed to load $1: No such file or directory', $m), "]
"; return true;}); var_dump(fopen("data:,abc","r"), file_get_contents("data:,abc"),file("data:,abc"),copy("data:,abc","php://memory"),fopen("compress.zlib://data:,abc","r"),fopen("php://filter/resource=data:,abc","r"), readfile("data:,abc"), md5_file("data:,abc"),getimagesize("data:,abc"),parse_ini_file("data:,abc"),simplexml_load_file("data:,abc"),is_file("data:,abc"),fopen("DATA:,abc","r"),fopen("http://127.0.0.1:1/","r"));
