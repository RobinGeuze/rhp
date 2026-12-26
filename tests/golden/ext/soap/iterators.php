<?php
// A Traversable sent as a SOAP array: its elements are copied without a
// frame of their own, and no function of the engine's is left behind.
class Elements implements IteratorAggregate
{
    function __construct(private bool $fail) {}
    function getIterator(): Iterator
    {
        echo trace(new Exception), "\n";
        yield 'a' => 1;
        yield 'b' => 2;
        yield 'a' => 3;
        if ($this->fail) { throw new Exception('no more'); }
    }
}
class Client extends SoapClient
{
    function __doRequest(string $request, string $location, string $action, int $version, bool $oneWay = false, ?string $uriParserClass = null): ?string
    {
        echo $request;
        return '';
    }
}
function trace(Exception $e) { return str_replace(__DIR__ . '/', '', $e->getTraceAsString()); }
function __soap_iterator_to_array() { return 'mine'; }
echo __soap_iterator_to_array(), "\n";
$client = new Client(null, ['location' => 'http://localhost/', 'uri' => 'urn:x']);
foreach ([false, true] as $fail) {
    try {
        $client->f(new SoapVar(new Elements($fail), SOAP_ENC_ARRAY));
    } catch (Exception $e) {
        echo get_class($e), ': ', $e->getMessage(), "\n", trace($e), "\n";
    }
}
var_dump((new ReflectionClass('Soap\Sdl'))->getMethods(), method_exists('Soap\Sdl', '__elements'));
