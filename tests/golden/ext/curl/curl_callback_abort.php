<?php
// What a curl callback returns, or throws, decides whether the transfer goes on;
// NUL bytes and open_basedir in options.
$file = tempnam(sys_get_temp_dir(), 'rhpcurl');
file_put_contents($file, "hello world");
$url = "file://$file";

function go($h) {
    try {
        var_dump(curl_exec($h));
    } catch (Throwable $e) {
        do { echo get_class($e), ': ', $e->getMessage(), "\n"; } while ($e = $e->getPrevious());
    }
    var_dump(curl_errno($h)); // the texts differ between libcurl releases
}

echo "== a throwing callback aborts\n";
foreach (['WRITEFUNCTION', 'HEADERFUNCTION', 'PROGRESSFUNCTION', 'XFERINFOFUNCTION'] as $o) {
    echo "-- $o\n";
    $n = 0;
    $h = curl_init($url);
    curl_setopt($h, CURLOPT_RETURNTRANSFER, true);
    curl_setopt($h, CURLOPT_NOPROGRESS, $o === 'WRITEFUNCTION' || $o === 'HEADERFUNCTION');
    curl_setopt($h, constant("CURLOPT_$o"), function () use (&$n) { $n++; throw new Exception("no $n"); });
    go($h);
    var_dump($n);
}

echo "== an error handler that throws after the callback\n";
foreach ([CURLOPT_FILE, CURLOPT_WRITEHEADER] as $opt) {
    $h = curl_init($url);
    $fp = fopen('php://memory', 'w+');
    $in = fopen('php://memory', 'w+');
    curl_setopt($h, $opt, $fp);
    curl_setopt($h, CURLOPT_INFILE, $in);
    curl_setopt($h, CURLOPT_NOPROGRESS, false);
    curl_setopt($h, CURLOPT_XFERINFOFUNCTION, function () use ($fp, $in) {
        if (is_resource($fp)) { fclose($fp); fclose($in); }
        return 0;
    });
    set_error_handler(function ($no, $s) { echo "[$s]\n"; throw new ErrorException($s); });
    go($h);
    restore_error_handler();
    go($h);
}

echo "== read callback results\n";
$out = tempnam(sys_get_temp_dir(), 'rhpcurl');
foreach (['', 'abc', 0, 5, -1, CURL_READFUNC_ABORT, CURL_READFUNC_ABORT + 0.0, null, false, [], 'throw'] as $r) {
    file_put_contents($out, 'old');
    $h = curl_init("file://$out");
    curl_setopt($h, CURLOPT_UPLOAD, true);
    $first = true;
    curl_setopt($h, CURLOPT_READFUNCTION, function ($h, $s, $len) use ($r, &$first) {
        if (!$first) return '';
        $first = false;
        if ($r === 'throw') throw new Exception('read');
        return $r;
    });
    echo "-- ", json_encode($r), "\n";
    go($h);
    var_dump(file_get_contents($out));
}

echo "== option names in errors\n";
$h = curl_init();
$obj = new class { function __toString(): string { echo "converted\n"; return 'x'; } };
foreach (['ENCODING', 'ACCEPT_ENCODING', 'SSLKEYPASSWD', 'KEYPASSWD', 'USERPWD', 'COOKIEFILE', 'CAINFO', 'KRB4LEVEL', 'XOAUTH2_BEARER', 'URL'] as $o) {
    foreach ([['curl_setopt', constant("CURLOPT_$o"), "a\0b"], ['curl_setopt_array', [constant("CURLOPT_$o") => "a\0b"]]] as $c) {
        $f = array_shift($c);
        try { var_dump($f($h, ...$c)); } catch (Error $e) { echo get_class($e), ': ', $e->getMessage(), "\n"; }
    }
}
foreach ([['a', "b\0", $obj], [$obj, "b\0"], 'str', null] as $v) {
    foreach (['HTTPHEADER', 'RTSPHEADER', 'QUOTE'] as $o) {
        if (!defined("CURLOPT_$o")) continue;
        try { var_dump(curl_setopt($h, constant("CURLOPT_$o"), $v)); } catch (Error $e) { echo get_class($e), ': ', $e->getMessage(), "\n"; }
    }
}
try { curl_init("a\0b"); } catch (Error $e) { echo get_class($e), ': ', $e->getMessage(), "\n"; }
unlink($out);
unlink($file);
echo "== open_basedir\n";
ini_set('open_basedir', '/nowhere');
set_error_handler(function ($no, $s) { echo "[$s]\n"; });
$h = curl_init($url);
go($h);
var_dump(curl_setopt($h, CURLOPT_POSTFIELDS, ['f' => new CURLFile('/etc/hosts')]));
var_dump(curl_setopt($h, CURLOPT_COOKIEFILE, "/etc/hosts\0x"));
$f = new CURLFile('x');
$f->name = "/nowhere/a\0b";
var_dump(@curl_setopt($h, CURLOPT_POSTFIELDS, ['f' => $f]));
