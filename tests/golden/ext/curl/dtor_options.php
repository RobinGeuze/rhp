<?php
// Values a curl handle keeps go with the option that is replaced or with
// the handle, and their destructors run there.
class D {
    function __construct(public $n) {}
    function __destruct() { echo "~$this->n\n"; }
    function h($c, $s) { return strlen($s); }
}
function f() {
    $d = new D(1); $c = curl_init();
    curl_setopt($c, CURLOPT_WRITEFUNCTION, function ($c, $s) use ($d) { return strlen($s); });
    unset($d); unset($c);
    echo "1\n"; echo "2\n";
}
f();
$c = curl_init();
curl_setopt($c, CURLOPT_HEADERFUNCTION, [new D(2), 'h']);
curl_setopt($c, CURLOPT_HEADERFUNCTION, null);
echo "1\n"; echo "2\n";
curl_setopt($c, CURLOPT_PRIVATE, new D(3));
curl_setopt($c, CURLOPT_PRIVATE, 1);
echo "1\n"; echo "2\n";
curl_setopt_array($c, [CURLOPT_PRIVATE => [new D(4)]]);
curl_reset($c);
echo "1\n"; echo "2\n";
$m = curl_multi_init();
curl_setopt($c, CURLOPT_PRIVATE, new D(5));
curl_multi_add_handle($m, $c);
$c = null;
echo "1\n"; echo "2\n";
$m = null;
echo "1\n"; echo "2\n";
$o = new stdClass;
$o->c = [curl_init()];
curl_setopt($o->c[0], CURLOPT_PRIVATE, new D(6));
unset($o->c[0]);
echo "1\n"; echo "2\n";
