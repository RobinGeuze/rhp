<?php ini_set("display_errors", "0"); // each fatal error ends one close, and user filters stop running
class F extends php_user_filter { function filter($in,$out,&$c,bool $closing): int { while ($b=stream_bucket_make_writeable($in)) { $c+=$b->datalen; stream_bucket_append($out,$b); } echo "filter {$this->params} ", var_export($closing, true), "\n"; if ($closing) throw new Exception("f".$this->params); return PSFS_PASS_ON; } function onClose(): void { echo "onClose {$this->params}\n"; throw new Exception("c".$this->params); } }
stream_filter_register('f','F');
$a=fopen('php://memory','w'); stream_filter_append($a,'f',STREAM_FILTER_WRITE,1); fwrite($a,'x');
$b=fopen('php://temp','w'); stream_filter_append($b,'f',STREAM_FILTER_WRITE,2);
$c=tmpfile(); stream_filter_append($c,'f',STREAM_FILTER_READ,3);
echo "end\n";
class W { public $context; private $n; function stream_open($p,$m,$o,&$op){ $this->n=$p; return true; } function stream_close(){ echo "close {$this->n}\n"; if ($this->n == "wst://2") exit("ex\n"); throw new Exception($this->n); } function stream_write($d){ return strlen($d); } function stream_flush(){ echo "flush {$this->n}\n"; return true; } }
stream_wrapper_register('wst','W'); $a=fopen('wst://1','w'); $b=fopen('wst://2','w'); $c=fopen('wst://3','w'); function f(){ static $s; $s=fopen('wst://4','w'); } f();
echo "end\n";
