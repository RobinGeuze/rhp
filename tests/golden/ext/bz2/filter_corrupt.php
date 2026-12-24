<?php
// What bzip2.decompress decompressed before an error is written at the close.
$f = sys_get_temp_dir() . '/rhp_bz2_corrupt_' . getmypid();
$src = implode('', array_map(fn ($i) => "The quick brown fox $i\n", range(1, 300)));
$good = bzcompress($src);
foreach ([5, 12, 40, 200, strlen($good) - 6, strlen($good) - 1] as $at) {
    $data = $good; $data[$at] = chr(ord($data[$at]) ^ 1);
    foreach ([null, 100] as $size) {
        $h = fopen($f, 'w');
        $x = stream_filter_append($h, 'bzip2.decompress', STREAM_FILTER_WRITE);
        $r = []; foreach (str_split($data, $size ?? strlen($data)) as $part) $r[] = @fwrite($h, $part);
        fclose($h);
        $out = file_get_contents($f);
        echo "$at ", $size ?? 'all', ' ', json_encode(array_slice($r, -3)), ' ', strlen($out), ' ', md5($out), "\n";
        file_put_contents($f, $data);
        $h = fopen($f, 'r'); if ($size) stream_set_chunk_size($h, $size);
        $x = stream_filter_append($h, 'bzip2.decompress', STREAM_FILTER_READ);
        $out = ''; while (is_string($d = @fread($h, 1000)) && $d !== '') $out .= $d;
        var_dump(feof($h), @stream_filter_remove($x), feof($h));
        $rest = stream_get_contents($h);
        echo strlen($out), ' ', strlen($rest), ' ', md5("$out|$rest"), "\n";
        fclose($h);
    }
}
unlink($f);
// Input that comes with the end of the stream makes bzip2.compress fail; what
// it compressed goes out when it is removed.
$h = fopen('php://temp', 'w+'); fwrite($h, 'some data'); rewind($h);
$x = stream_filter_append($h, 'bzip2.compress', STREAM_FILTER_READ);
var_dump(fread($h, 100), feof($h), stream_filter_remove($x), feof($h));
var_dump(bzdecompress(stream_get_contents($h)), feof($h));
