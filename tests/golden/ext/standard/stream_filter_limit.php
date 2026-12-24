<?php
// At most 16 filters in a php://filter chain (max_filter_count).
ob_start(fn ($s) => str_replace(__FILE__, 'F', $s));
set_include_path('.');
$u=fn($n)=>'php://filter/read='.implode('|',array_fill(0,$n,'string.rot13')).'/resource=data:,abc';
foreach([15,16,17,18] as $n){ echo "$n\n"; var_dump(file_get_contents($u($n))); }
foreach([0,2,"3",20,-1,'x'] as $lim){ $c=stream_context_create(['filter'=>['max_filter_count'=>$lim]]); echo "lim ",var_export($lim,true),"\n"; foreach([1,2,3,18] as $n) var_dump(file_get_contents($u($n),false,$c)); }
$c=stream_context_create(['filter'=>['max_filter_count'=>1]]);
var_dump(fopen('php://filter/string.rot13|string.rot13/resource=php://memory','r+',false,$c));
var_dump(fopen('php://filter/read=string.rot13/write=string.rot13/resource=php://memory','r+',false,$c));
var_dump(fopen('php://filter/read=string.rot13/string.rot13/resource=php://memory','r+',false,$c));
var_dump(fopen('php://filter/read=nope|nope2|string.rot13|string.rot13/resource=php://memory','r+',false,$c));
stream_context_set_default(['filter'=>['max_filter_count'=>1]]);
var_dump(file_get_contents($u(2)));
var_dump(include $u(2));
