<?php
// PharData neither reads, creates nor adds files that open_basedir keeps
// away.
$dir = realpath(sys_get_temp_dir()) . '/rhp_phardata_basedir_' . getmypid();
mkdir("$dir/in", 0777, true);
// (under another name: php remembers the archives it has opened)
$p = new PharData("$dir/made.tar");
$p['a.txt'] = 'secret';
foreach (['out.tar', 'in/ok.tar', 'in/late.tar'] as $copy) {
    copy("$dir/made.tar", "$dir/$copy");
}
unset($p);

function attempt(string $label, callable $f): void {
    global $dir;
    echo "-- $label: ";
    try {
        echo json_encode($f()), "\n";
    } catch (Throwable $e) {
        echo get_class($e), ': ', str_replace($dir, '', $e->getMessage()), "\n";
    }
}
$refused = [];
set_error_handler(function (int $no, string $msg) use (&$refused, $dir): bool {
    $refused[preg_replace('/ is not within.*/', '', str_replace($dir, '', $msg))] = true;
    return true;
});
ini_set('open_basedir', "$dir/in");
attempt('read outside', fn() => (new PharData("$dir/out.tar"))['a.txt']->getContent());
attempt('create outside', function () use ($dir) {
    $p = new PharData("$dir/new.tar");
    $p['a'] = 'b';
});
attempt('phar://', fn() => file_get_contents("phar://$dir/out.tar/a.txt"));
attempt('inside', function () use ($dir) {
    $p = new PharData("$dir/in/new.tar");
    $p['a'] = 'b';
    return [count($p), count(new PharData("$dir/in/ok.tar"))];
});
$ok = new PharData("$dir/in/ok.tar");
attempt('add a file from outside', fn() => $ok->addFile("$dir/out.tar", 'x'));
attempt('build from outside', fn() => $ok->buildFromIterator(new ArrayIterator(['x' => "$dir/out.tar"])));
attempt('extract to outside', fn() => $ok->extractTo("$dir/x"));
$late = new PharData("$dir/in/late.tar");
mkdir("$dir/in/deep");
ini_set('open_basedir', "$dir/in/deep");
attempt('write once it is outside', function () use ($late) { $late['b'] = 'c'; });
echo implode("\n", array_keys($refused)), "\n";
