<?php
// A fatal error while a client that throws works is no error but a
// SoapFault, thrown where the client's method ends: no finally runs on the
// way, and the script goes on.
error_reporting(E_ALL & ~E_DEPRECATED);
class Client extends SoapClient {
    public ?Closure $answer = null;
    function __doRequest(string $request, string $location, string $action, int $version, bool $oneWay = false, ?string $uriParserClass = null): ?string { return ($this->answer)(); }
}
function client(Closure $answer): Client { $c = new Client(null, ['uri' => 'u', 'location' => 'l']); $c->answer = $answer; return $c; }
function attempt(string $what, Closure $answer): void {
    $c = client($answer);
    for ($i = 0; $i < 2; $i++) {
        try { var_dump($c->f()); } catch (SoapFault $e) { echo "$what: ", $e->faultcode, ': ', $e->getMessage(), ', line ', $e->getLine(), "\n"; }
    }
}
attempt('user error', fn() => trigger_error('boom', E_USER_ERROR));
attempt('compile error', fn() => eval('interface I { private function f(); }'));
$n = 0;
attempt('linking', function () use (&$n) { $n++; eval("class X$n implements Countable {}"); });
attempt('finally', function () { try { array_map(fn($x) => trigger_error("deep $x", E_USER_ERROR), [1]); } finally { echo "never\n"; } });
attempt('buffer', function () { ob_start(); echo "kept\n"; trigger_error('buffered', E_USER_ERROR); });
var_dump(ob_get_level());
while (ob_get_level()) { ob_end_flush(); }

echo "-- a client in a client\n";
$inner = client(fn() => trigger_error('inner', E_USER_ERROR));
attempt('outer', function () use ($inner) {
    try { $inner->f(); } catch (SoapFault $e) { echo 'caught ', $e->getMessage(), "\n"; } finally { echo "finally\n"; }
    trigger_error('outer', E_USER_ERROR);
});

echo "-- a handler takes a user error\n";
set_error_handler(function ($no, $msg) { echo "handler: $msg\n"; return true; });
attempt('handled', function () { trigger_error('mine', E_USER_ERROR); return ''; });
echo "-- an exception goes through\n";
try { client(fn() => throw new LogicException('logic'))->f(); } catch (LogicException $e) { echo $e->getMessage(), "\n"; }
var_dump(error_get_last()['message']);
