<?php
// Copies between descriptors: a socket's read timeout ends one well, a
// non-blocking read without data does not, and a socket that takes no more
// gets what fits.
$dir = sys_get_temp_dir() . '/rhp_copy_waits';
@mkdir($dir);
chdir($dir);
function pair() { return stream_socket_pair(STREAM_PF_UNIX, STREAM_SOCK_STREAM, 0); }
function show($label, $f) { echo $label, ': ', json_encode($f()), "\n"; }

show('file_put_contents, timeout', function () {
    [$a, $b] = pair();
    fwrite($a, 'abc');
    stream_set_timeout($b, 0, 50000);
    $r = file_put_contents('o', $b);
    return [$r, file_get_contents('o'), stream_get_meta_data($b)['timed_out'], feof($b)];
});
show('with data read ahead', function () {
    [$a, $b] = pair();
    fwrite($a, "line\nabc");
    $line = fgets($b);
    stream_set_timeout($b, 0, 50000);
    return [$line, file_put_contents('o', $b), file_get_contents('o')];
});
show('stream_copy_to_stream, timeout', function () {
    [$a, $b] = pair();
    fwrite($a, 'abc');
    stream_set_timeout($b, 0, 50000);
    $o = fopen('o', 'w');
    return [stream_copy_to_stream($b, $o, 10), stream_copy_to_stream($b, $o, 3), ftell($b), ftell($o)];
});
show('to memory, timeout', function () {
    [$a, $b] = pair();
    fwrite($a, 'abc');
    stream_set_timeout($b, 0, 50000);
    return stream_copy_to_stream($b, fopen('php://memory', 'w'));
});
show('closed peer', function () {
    [$a, $b] = pair();
    fwrite($a, 'abc');
    fclose($a);
    return file_put_contents('o', $b);
});
show('non-blocking source', function () {
    [$a, $b] = pair();
    stream_set_blocking($b, false);
    $r = [file_put_contents('o', $b)];
    fwrite($a, 'abc');
    $r[] = file_put_contents('o', $b);
    $r[] = file_get_contents('o');
    return $r;
});
file_put_contents('big', str_repeat('0123456789', 100000));
show('full non-blocking target', function () {
    [$a, $b] = pair();
    stream_set_blocking($a, false);
    stream_set_blocking($b, false);
    $f = fopen('big', 'r');
    $sent = stream_copy_to_stream($f, $a);
    $got = '';
    while (($s = fread($b, 8192)) !== '' && $s !== false) {
        $got .= $s;
    }
    $more = stream_copy_to_stream($f, $a, 5);
    $next = fread($b, 100);
    return [is_int($sent), $sent > 0 && $sent < 1000000, strlen($got) === $sent,
        $more, $got . $next === str_repeat('0123456789', intdiv($sent + 5, 10)) . substr('0123456789', 0, ($sent + 5) % 10)];
});
array_map('unlink', ['o', 'big']);
chdir('..');
rmdir($dir);
