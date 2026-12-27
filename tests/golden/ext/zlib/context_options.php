<?php
// The options of deflate_init() and inflate_init().
ob_start(fn ($s) => str_replace(__FILE__, 'F', $s));
class S { function __toString(){ return '5'; } }
class O { public $level=5; private $window=99; public $dictionary='abc'; public $q; }
class U { public int $level; public ?int $window=null; }
foreach(['deflate_init','inflate_init'] as $fn) {
 foreach ([[ZLIB_ENCODING_RAW,new O],[ZLIB_ENCODING_RAW,new U],[99],[99,['window'=>99]],[1,2],[ZLIB_ENCODING_RAW,null],[ZLIB_ENCODING_RAW,'x'],[ZLIB_ENCODING_RAW,function(){}],[ZLIB_ENCODING_RAW,['dictionary'=>5]],[ZLIB_ENCODING_RAW,['dictionary'=>['a','']]],[ZLIB_ENCODING_RAW,['dictionary'=>["a\0"]]],[ZLIB_ENCODING_RAW,['dictionary'=>[[]]]],[ZLIB_ENCODING_RAW,['dictionary'=>null]],[99,['dictionary'=>5]]] as $i=>$a) { echo "== $fn $i\n"; try { var_dump($fn(...$a)); } catch(Throwable $e){ echo get_class($e),': ',$e->getMessage(),"\n"; } }
 foreach(['level','memory','window','strategy'] as $k) foreach([null,true,8,300,1.5,'8','8x','x',[],new stdClass,new S] as $i=>$v) { echo "== $fn $k $i\n"; try { var_dump($fn(ZLIB_ENCODING_RAW,[$k=>$v])); } catch(Throwable $e){ echo get_class($e),': ',$e->getMessage(),"\n"; } }
}
set_error_handler(function($n,$m){ throw new Exception($m); });
foreach([new O,['level'=>'8x'],['window'=>'8x']] as $o) foreach(['deflate_init','inflate_init'] as $fn)  try { var_dump($fn(ZLIB_ENCODING_RAW,$o)); } catch(Throwable $e){ do { echo get_class($e),': ',$e->getMessage(),"\n"; } while($e=$e->getPrevious()); }
