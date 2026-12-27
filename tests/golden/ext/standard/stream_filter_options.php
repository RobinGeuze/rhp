<?php
// The parameters of the zlib and bzip2 filters.
ob_start(fn ($s) => str_replace(__FILE__, 'F', $s));
class T { public $level='9'; public $window=15; public $blocks=3; public $work=9; public $small=1; public $concatenated=true; public $write_seek_mode='bogus'; private $memory=99; }
class S { function __toString(){ return '5'; } }
$vals=[null,true,false,1,1.5,'5','5x','x',[],new T,new stdClass,fopen('php://memory','r'), function(){} ];
foreach(['zlib.deflate','zlib.inflate','bzip2.compress','bzip2.decompress','convert.base64-encode','string.rot13','convert.iconv.a/b','dechunk','consumed'] as $f) foreach($vals as $i=>$v){ echo "== $f $i\n"; $h=fopen('php://memory','w+'); var_dump((bool)stream_filter_append($h,$f,STREAM_FILTER_WRITE,$v)); }
foreach(['zlib.deflate'=>['level','window','memory'],'zlib.inflate'=>['window'],'bzip2.compress'=>['blocks','work'],'bzip2.decompress'=>['small','concatenated']] as $f=>$ks) foreach($ks as $k) foreach([null,true,false,1,5,300,-3,1.5,1e30,'5','5x','x','1e40','2.5',[],[1],new stdClass,new S,NAN] as $i=>$v){ echo "== $f $k $i\n"; $h=fopen('php://memory','w+'); var_dump((bool)stream_filter_append($h,$f,STREAM_FILTER_WRITE,[$k=>$v])); }
set_error_handler(function($n,$m){ throw new Exception($m); });
foreach(['zlib.deflate','zlib.inflate','bzip2.compress','bzip2.decompress'] as $f) foreach([new T,['blocks'=>'5x'],['write_seek_mode'=>[]],['write_seek_mode'=>new stdClass],['level'=>1e30]] as $v) { echo "== $f\n"; try { var_dump((bool)stream_filter_append($h,$f,STREAM_FILTER_WRITE,$v)); } catch(Throwable $e){ do { echo get_class($e),': ',$e->getMessage(),"\n"; } while($e=$e->getPrevious()); } }
