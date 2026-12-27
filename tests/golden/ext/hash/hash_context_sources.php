<?php
// hash_update_stream() and hash_update_file(): arguments and failing reads;
// members of a serialized context that are named like anything.
ob_start(fn ($s) => str_replace(__DIR__, 'D', $s));
$closed = fopen('php://memory', 'r'); fclose($closed);
$done = hash_init('md5'); hash_final($done);
$small = function (int $n) { $h = fopen('php://memory', 'w+'); fwrite($h, 'abc'); rewind($h); $c = hash_init('md5'); return [hash_update_stream($c, $h, $n), hash_final($c)]; };
foreach ([
    fn () => hash_file('md5', __DIR__), fn () => hash_hmac_file('md5', __DIR__, 'k'),
    fn () => hash_update_file(hash_init('md5'), __DIR__), fn () => hash_update_file(hash_init('md5'), __DIR__ . '/none'),
    fn () => hash_update_file(hash_init('md5'), ''), fn () => hash_update_file(hash_init('md5'), "a\0b"),
    fn () => hash_update_file(hash_init('md5'), __FILE__, fopen('php://memory', 'r')), fn () => hash_update_file(hash_init('md5'), __FILE__, 5),
    fn () => hash_update_file(hash_init('md5'), 'data:,abc', stream_context_create()), fn () => hash_update_file(hash_init('md5'), 'nowrap://abc'),
    fn () => hash_update_file($done, __FILE__, 5), fn () => hash_update_file($done, __FILE__), fn () => hash_update_file(new stdClass, 'x'),
    function () { $c = hash_init('md5'); return [hash_update_file($c, 'php://filter/string.toupper/resource=data:,abc'), hash_final($c), md5('ABC')]; },
    function () { $c = hash_init('xxh3'); hash_update($c, str_repeat('ab', 2000)); $d = clone $c; hash_update_file($c, 'data:,xyz'); return [hash_final($c) === hash('xxh3', str_repeat('ab', 2000) . 'xyz'), hash_final($d) === hash('xxh3', str_repeat('ab', 2000))]; },
    fn () => hash_update_stream(hash_init('md5'), 5), fn () => hash_update_stream(hash_init('md5'), $closed),
    fn () => hash_update_stream(hash_init('md5'), stream_context_create()), fn () => hash_update_stream(hash_init('md5'), fopen(__DIR__, 'r')),
    fn () => hash_update_stream($done, $closed), fn () => hash_update_stream($done, fopen('php://memory', 'r')),
    fn () => $small(200000000), fn () => $small(PHP_INT_MAX), fn () => $small(PHP_INT_MIN), fn () => $small(2), fn () => $small(0),
    fn () => hash_update($done, 'x'), fn () => hash_update(hash_init('md5'), []),
] as $i => $f) {
    echo "$i ";
    try { var_dump($f()); } catch (Throwable $e) { echo get_class($e), ': ', $e->getMessage(), "\n"; }
}
$state = hash_init('md5')->__serialize();
foreach ([['__c' => 'x'], ['__d' => 'xxh3', '__k' => 'k', '__algo' => 'sha1', '__o' => 7, '__init' => 3], ["\0HashContext\0__c" => 'z'], ["\0HashContext\0z" => 'z'], ["\0*\0p" => 'z'], ["\0x" => 1], ["\0NoSuch\0__c" => 1], [5 => 1, '-7' => 2], ['' => 1]] as $i => $members) {
    $state[4] = $members;
    $c = unserialize('O:11:"HashContext":' . substr(serialize($state), 2));
    if ($i !== 2) echo str_replace("\0", '~', serialize($c->__serialize()[4])), "\n";
    hash_update($c, 'abc'); $d = hash_copy($c); hash_update($d, 'd');
    echo hash_final($c), ' ', hash_final($d), "\n";
}
