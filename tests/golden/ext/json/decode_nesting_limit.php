<?php
// The parser's own stack limit (YYMAXDEPTH) is met before $depth.
foreach([2490,2499,2500,2510,4995,4996,4997,4998,4999,5000] as $n) { echo $n; foreach([[str_repeat('{"a":',$n).'1'.str_repeat('}',$n)],[str_repeat('[1,',$n).'1'.str_repeat(']',$n)],[str_repeat('[',$n).str_repeat(']',$n)],[str_repeat('{"b":1,"a":',$n).'1'.str_repeat('}',$n)],[str_repeat('[',$n)]] as [$s]) { json_decode($s,true,200000); echo ' ',json_last_error_msg(),json_last_error(); json_validate($s,200000); echo ' ',json_last_error_msg(); } echo "\n"; }
