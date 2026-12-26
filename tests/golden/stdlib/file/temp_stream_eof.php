<?php
// When feof() turns true on temporary, memory and data: streams.
foreach(['php://temp','php://memory','php://temp/maxmemory:1','data:,ab%0Acd'] as $u){ $f=fopen($u,$u[0]=='d'?'r':'w+'); if($u[0]!='d') fwrite($f,"ab\ncd");
foreach([fn()=>[fgets($f),fread($f,2)],
    fn()=>[fgets($f),fgets($f)],
    fn()=>[stream_get_line($f,10,"\n"),stream_get_line($f,10,"\n")],
    fn()=>[fread($f,5)],
    fn()=>[fgets($f),fgetc($f)],
    fn()=>[stream_get_contents($f)],
    fn()=>[fread($f,3),fgets($f)],
    fn()=>[fpassthru($f)],
    fn()=>[fgets($f,3)],
    fn()=>[fgetc($f),fgets($f,3)]] as $i=>$g){ rewind($f); foreach($g() as $v) echo json_encode($v),' '; echo (int)feof($f),' ',ftell($f),"\n"; } }
