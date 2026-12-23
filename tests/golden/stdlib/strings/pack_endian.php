<?php
// pack() and unpack() with the `<` and `>` modifiers: every format code,
// alone, with a count and with `*`.
// The directory of the script is not part of the output.
function strip_dir($s) { return str_replace(__DIR__ . '/', '', $s); }
ob_start('strip_dir');
function t($f){ try{ $r=$f(); echo is_string($r)?bin2hex($r):json_encode($r),"\n"; }catch(Throwable $e){ echo get_class($e),': ',$e->getMessage(),"\n"; } }
foreach(str_split('sSlLqQfdnNvVJPgGeEcCiIxX@aAZhHB?') as $c) foreach(['<','>',''] as $m) foreach(['','2','*'] as $r){ echo "$c$m$r "; $arg=in_array($c,['a','A','Z','h','H'])?["12"]:(in_array($c,['x','X','@'])?[]:[-2,3]); t(fn()=>pack("$c$m$r",...$arg)); echo "  "; t(fn()=>unpack("$c$m{$r}n/C",str_repeat("\x01\x82\xf3\x04",4))); }
t(fn()=>pack("s><",1)); t(fn()=>pack("<s",1)); t(fn()=>unpack("s>>x","abcd")); t(fn()=>pack("s >",1)); t(fn()=>pack("s>2l<",1,2,3)); t(fn()=>unpack("s>2a/l<b","\0\1\0\2\3\0\0\0")); t(fn()=>pack("n>",));
