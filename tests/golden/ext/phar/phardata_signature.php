<?php
// A tar's .phar/signature.bin signs everything before it: PharData refuses
// an archive that was changed, and signs what it writes again.
$dir = sys_get_temp_dir() . '/rhp_phardata_sig_' . getmypid();
mkdir($dir);

function entry(string $name, string $data, string $type = '0'): string {
    $h = str_pad($name, 100, "\0") . "0000644\0" . str_repeat("\0", 16)
        . sprintf('%011o', strlen($data)) . "\0" . sprintf('%011o', 1700000000) . "\0"
        . '        ' . $type . str_repeat("\0", 100) . "ustar\00000";
    $h = str_pad($h, 512, "\0");
    $sum = array_sum(array_map('ord', str_split($h)));
    $h = substr_replace($h, sprintf('%07o', $sum) . "\0", 148, 8);
    return $h . str_pad($data, (int) (ceil(strlen($data) / 512) * 512), "\0");
}
function sig(string $body, int $type, string $hash): string {
    return $body . entry('.phar/signature.bin', pack('VV', $type, strlen($hash)) . $hash);
}
$end = str_repeat("\0", 1024);

function show(string $label, string $file, string $data, ?callable $then = null): void {
    global $dir;
    file_put_contents("$dir/$file", $data);
    echo "-- $label: ";
    try {
        $p = new PharData("$dir/$file");
        echo count($p), ' ', $p['a.txt']->getContent(), ' ', json_encode($p->getSignature()), "\n";
        if ($then) {
            $then($p);
        }
    } catch (Throwable $e) {
        echo get_class($e), ': ', str_replace(realpath($dir), '', $e->getMessage()), "\n";
    }
}

$body = entry('a.txt', 'hello world') . entry('b/c.txt', str_repeat('x', 700));
$types = [1 => 'md5', 2 => 'sha1', 3 => 'sha256', 4 => 'sha512'];
foreach ($types as $type => $algo) {
    $tar = sig($body, $type, hash($algo, $body, true)) . $end;
    show($algo, "$algo.tar", $tar);
    show("$algo gz", "$algo.tar.gz", gzencode($tar));
    show("$algo changed", "$algo-bad.tar", str_replace('hello', 'jello', $tar));
    show("$algo changed gz", "$algo-bad.tar.gz", gzencode(str_replace('hello', 'jello', $tar)));
    show("$algo short", "$algo-short.tar", sig($body, $type, 'abc') . $end);
}
show('unsigned', 'none.tar', $body . $end);
show('unknown type', 'unknown.tar', sig($body, 9, str_repeat('h', 32)) . $end);
show('openssl without a key', 'ossl.tar', sig($body, 16, str_repeat('h', 64)) . $end);
show('too large', 'large.tar', sig($body, 4, str_repeat('h', 600)) . $end);
show('empty', 'empty.tar', $body . entry('.phar/signature.bin', 'x') . $end);
$signed = sig($body, 3, hash('sha256', $body, true));
show('one closing block', 'one.tar', $signed . str_repeat("\0", 512));
show('entries after it', 'after.tar', $signed . entry('z.txt', 'late') . $end);
file_put_contents("$dir/key.tar.pubkey", 'key');
show('a key, but a hash', 'key.tar', $signed . $end);
$stub = $body . entry('.phar/stub.php', '<?php __HALT_COMPILER();');
show('a stub, unsigned', 'stub.tar', $stub . $end);

// Written again: signed with the same type, and it opens again.
foreach ($types as $type => $algo) {
    show("$algo rewritten", "w$algo.tar", sig($body, $type, hash($algo, $body, true)) . $end, function ($p) use ($dir, $algo) {
        $p['new.txt'] = 'more';
        $a = $p->getSignature();
        echo $a['hash_type'], ' ', strlen($a['hash']), "\n";
        $raw = file_get_contents("$dir/w$algo.tar");
        $at = strpos($raw, '.phar/signature.bin');
        var_dump(strtoupper(hash($algo, substr($raw, 0, $at))) === $a['hash'], strlen($raw));
        copy("$dir/w$algo.tar", "$dir/again-$algo.tar");
        $q = new PharData("$dir/again-$algo.tar");
        var_dump($q->getSignature() === $a, count($q), $q['new.txt']->getContent());
    });
}
show('compress() leaves it out', 'conv.tar', $signed . $end, function ($p) {
    $q = $p->compress(Phar::GZ);
    var_dump($q->getSignature(), count($q));
});

array_map('unlink', glob("$dir/*"));
rmdir($dir);
