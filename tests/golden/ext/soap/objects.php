<?php
// The objects a message is made of: whose properties are encoded, what a
// conversion that throws leaves of the rest, and callbacks that cannot be
// called.
ob_start(fn($s) => str_replace(__DIR__ . '/', '', $s));
class Client extends SoapClient {
    function __doRequest(string $request, string $location, string $action, int $version, bool $oneWay = false, ?string $uriParserClass = null): string {
        echo preg_replace('/.*<SOAP-ENV:Body>|<\/SOAP-ENV:Body>.*/s', '', $request), "\n";
        return '';
    }
}
function attempt(string $what, callable $f): void {
    echo "$what: ";
    try { $f(); } catch (Throwable $e) { for (; $e; $e = $e->getPrevious()) { echo $e::class, ': ', $e->getMessage(), "\n"; } }
}
class Lazy { public $x = 5; protected $y = 6; }
#[AllowDynamicProperties] class Dynamic { public $z = 1; }
$dynamic = new Dynamic;
$dynamic->{'5'} = 'five';
$dynamic->{'a-b'} = 2;
$lazy = new ReflectionClass('Lazy');
$values = [
    'simplexml' => new SimpleXMLElement('<a z="1"><b>1</b><b>2</b><c><d/></c></a>'),
    'elements' => (new SimpleXMLElement('<a><b>1</b><b>2</b></a>'))->b,
    'ghost' => $lazy->newLazyGhost(function ($o) { echo "init\n"; $o->x = 1; (fn() => $this->y = 2)->call($o); }),
    'proxy' => $lazy->newLazyProxy(function () { echo "init\n"; return new Lazy; }),
    'broken' => $lazy->newLazyGhost(function () { throw new Exception('no init'); }),
    'numbers' => (object) [1, 'b' => 2, 7 => 3],
    'dynamic' => $dynamic,
    'array' => [5 => 'x', 'a' => 1],
    'interval' => new DateInterval('P1D'),
];
$c = new Client(null, ['location' => 'l', 'uri' => 'u']);
foreach ($values as $what => $v) { attempt($what, fn() => $c->f($v)); }

echo "-- lists\n";
$wsdl = fn(string $type) => 'data:text/xml,' . rawurlencode('<definitions name="T" targetNamespace="urn:t" xmlns:tns="urn:t" xmlns:s="urn:s" xmlns:xsd="http://www.w3.org/2001/XMLSchema" xmlns:soap="http://schemas.xmlsoap.org/wsdl/soap/" xmlns="http://schemas.xmlsoap.org/wsdl/"><types><xsd:schema targetNamespace="urn:s">' . $type . '</xsd:schema></types><message name="in"><part name="p" type="s:T0"/></message><message name="out"/><portType name="PT"><operation name="f"><input message="tns:in"/><output message="tns:out"/></operation></portType><binding name="B" type="tns:PT"><soap:binding style="rpc" transport="http://schemas.xmlsoap.org/soap/http"/><operation name="f"><soap:operation soapAction="x"/><input><soap:body use="literal" namespace="urn:t"/></input><output><soap:body use="literal"/></output></operation></binding><service name="S"><port name="P" binding="tns:B"><soap:address location="http://127.0.0.1:1/"/></port></service></definitions>');
class Throws { function __toString(): string { echo "[string]"; throw new Exception('string'); } }
foreach (['base64Binary', 'hexBinary', 'string'] as $type) {
    $c = new Client($wsdl("<xsd:simpleType name=\"T0\"><xsd:list itemType=\"xsd:$type\"/></xsd:simpleType>"), ['cache_wsdl' => WSDL_CACHE_NONE]);
    foreach ([[[1]], [new stdClass, [1]], [new Throws, new Throws, [1]], ['a', 2.5, true]] as $i => $list) { attempt("$type $i", fn() => $c->f($list)); }
}

echo "-- a struct after what threw\n";
class Magic { function __isset($n) { echo "[isset $n]"; return true; } function __get($n) { echo "[get $n]"; return $n === 'a' ? new Throws : 'v'; } }
$c = new Client($wsdl('<xsd:complexType name="T0"><xsd:sequence><xsd:element name="a" type="xsd:string"/><xsd:element name="b" type="xsd:string"/></xsd:sequence></xsd:complexType>'), ['cache_wsdl' => WSDL_CACHE_NONE]);
attempt('magic', fn() => $c->f(new Magic));

echo "-- typemaps\n";
class Hidden { private static function m() {} }
foreach (['nosuch', ['Hidden', 'm'], [new Hidden, 'n']] as $f) {
    $c = new Client(null, ['location' => 'l', 'uri' => 'u', 'typemap' => [['type_ns' => 'urn:q', 'type_name' => 'q', 'to_xml' => $f]]]);
    attempt('to_xml', fn() => $c->f(new SoapVar(1, XSD_INT, 'q', 'urn:q')));
    $c = new Client($wsdl('<xsd:simpleType name="T0"><xsd:restriction base="xsd:string"/></xsd:simpleType>'), ['cache_wsdl' => WSDL_CACHE_NONE, 'typemap' => [['type_ns' => 'urn:s', 'type_name' => 'T0', 'to_xml' => $f]]]);
    attempt('to_xml of a WSDL', fn() => $c->f('x'));
}

echo "-- xsd:any elements of the same name\n";
$s = new SoapServer($wsdl('<xsd:complexType name="T0"><xsd:sequence><xsd:element name="z" type="xsd:string"/><xsd:any/></xsd:sequence></xsd:complexType>'), ['cache_wsdl' => WSDL_CACHE_NONE, 'send_errors' => true]);
$s->addFunction('f');
function f($p) { global $got; $got = json_encode($p); }
foreach (['<a i:type="x:int">1</a><a i:type="x:int">2</a>', '<b>t</b><a i:type="x:int">1</a><c i:type="x:int">3</c><a i:type="x:int">2</a>', '<b>t</b><a i:nil="1"/><a i:type="x:int">2</a><a i:type="x:int">3</a><c i:type="x:int">4</c><c i:nil="1"/>'] as $any) {
    ob_start();
    $s->handle('<E:Envelope xmlns:E="http://schemas.xmlsoap.org/soap/envelope/" xmlns:i="http://www.w3.org/2001/XMLSchema-instance" xmlns:x="http://www.w3.org/2001/XMLSchema"><E:Body><m:f xmlns:m="urn:t"><p>' . $any . '</p></m:f></E:Body></E:Envelope>');
    ob_end_clean();
    echo $got, "\n";
}

echo "-- a server without a constructor\n";
$s = (new ReflectionClass('SoapServer'))->newInstanceWithoutConstructor();
attempt('no class', fn() => $s->setClass('nosuch'));
attempt('class', fn() => $s->setClass('Hidden'));
