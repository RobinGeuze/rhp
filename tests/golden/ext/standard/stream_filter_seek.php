<?php
// Which seeks a filtered stream follows, and write_seek_mode.
ob_start(fn ($s) => str_replace(__FILE__, 'F', $s));
$path = tempnam(sys_get_temp_dir(), 'flt');
file_put_contents($path, "hello world\nline two\nline three\n");
function t($name, $f) { echo "--- $name\n"; $f(); }
foreach (['string.toupper','convert.base64-encode','consumed','dechunk','zlib.deflate','bzip2.compress','convert.iconv.UTF-8/UTF-16LE'] as $f) t($f, function() use($f, $path) {
  $h = fopen($path,'r+'); var_dump(fread($h,3));
  $r=stream_filter_append($h,$f,STREAM_FILTER_READ);
  $s=stream_get_contents($h); var_dump(bin2hex($s)); var_dump(ftell($h));
  var_dump(fseek($h,3)); var_dump(ftell($h)); var_dump(fseek($h,0)); var_dump(ftell($h)); var_dump(bin2hex(stream_get_contents($h)));
  var_dump(rewind($h), fseek($h,-1,SEEK_CUR), fseek($h,0,SEEK_END), fseek($h, 5, SEEK_CUR));
  fclose($h);
});
foreach ([null, 'preserve','reset','strict','bogus', [], 1] as $m) t("write ".var_export($m,true), function() use($m) {
  $h = fopen('php://memory','w+'); 
  $r=stream_filter_append($h,'convert.base64-encode',STREAM_FILTER_WRITE, $m===null ? [] : ['write_seek_mode'=>$m]);
  if(!$r) return;
  var_dump(fwrite($h,"abcd")); var_dump(ftell($h)); var_dump(fseek($h,2), ftell($h)); var_dump(fwrite($h,"x")); var_dump(fseek($h,0)); var_dump(fwrite($h,'zz')); 
  stream_filter_remove($r); rewind($h); var_dump(stream_get_contents($h));
});
unlink($path);
