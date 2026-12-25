<?php
// readfile() of compress.* streams: how much came, and -1 when the first
// read already fails.
$f = tempnam(sys_get_temp_dir(), 'rhp');
$gz = gzencode(str_repeat("line\n", 4));
$bz = bzcompress("bzipped\n");
$cases = [
    'gz' => ['compress.zlib', $gz], 'not gz' => ['compress.zlib', "plain\n"], 'gz cut' => ['compress.zlib', substr($gz, 0, 14)],
    'bz2' => ['compress.bzip2', $bz], 'not bz2' => ['compress.bzip2', "plain\n"], 'bz2 cut' => ['compress.bzip2', substr($bz, 0, 20)],
    'empty gz' => ['compress.zlib', ''], 'empty bz2' => ['compress.bzip2', ''],
];
foreach ($cases as $name => [$scheme, $data]) {
    file_put_contents($f, $data);
    echo "$name\n";
    var_dump(readfile("$scheme://$f"));
}
unlink($f);
var_dump(@readfile("compress.zlib://$f"), @readfile("compress.bzip2://$f"));
