<?php
// Results of callbacks that need a conversion, or are references.
$file = tempnam(sys_get_temp_dir(), 'rhpcurl');
file_put_contents($file, 'hello');
$out = tempnam(sys_get_temp_dir(), 'rhpcurl');

echo "== an object counts as 1, also when the warning is thrown\n";
file_put_contents($file, 'h');
foreach ([false, true] as $throw) {
    set_error_handler(function ($no, $s) use ($throw) { echo "[$s]\n"; if ($throw) throw new ErrorException($s); });
    foreach ([new stdClass, fn() => 1] as $r) {
        $c = curl_init("file://$file");
        curl_setopt($c, CURLOPT_WRITEFUNCTION, fn() => $r);
        try { var_dump(curl_exec($c)); } catch (Exception $e) { echo get_class($e), "\n"; }
        var_dump(curl_errno($c));
    }
    restore_error_handler();
}

echo "== a read callback that returns a reference\n";
$q = 'q';
foreach ([function () use (&$q) { $r = $q; $q = ''; return $r; }, function &() { static $n = 'q'; return $n; }] as $f) {
    $c = curl_init("file://$out");
    curl_setopt_array($c, [CURLOPT_UPLOAD => true, CURLOPT_READFUNCTION => $f]);
    var_dump(curl_exec($c), file_get_contents($out));
}
unlink($file);
unlink($out);
