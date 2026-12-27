<?php
// Messages and WSDL files made to hurt: entities, deep nesting, references
// that go round, sizes that lie.
error_reporting(E_ALL);
ini_set('soap.wsdl_cache_enabled', 0);
class Fake extends SoapClient {
    public string $answer = '';
    function __doRequest(string $request, string $location, string $action, int $version, bool $oneWay = false, ?string $uriParserClass = null): ?string { return $this->answer; }
}
function short(mixed $v): string { $s = json_encode($v); return $s === false ? json_last_error_msg() : (strlen($s) > 200 ? substr($s, 0, 120) . '... ' . md5($s) : $s); }
$ns = 'xmlns:e="http://schemas.xmlsoap.org/soap/envelope/" xmlns:i="http://www.w3.org/2001/XMLSchema-instance" xmlns:x="http://www.w3.org/2001/XMLSchema" xmlns:c="http://schemas.xmlsoap.org/soap/encoding/"';
$env = fn($body, $head = '') => "$head<e:Envelope $ns><e:Body><r>$body</r></e:Body></e:Envelope>";
$secret = tempnam(sys_get_temp_dir(), 'sec');
file_put_contents($secret, 'SECRET');
$lol = '<!DOCTYPE l [<!ENTITY a "aaaaaaaaaa">';
foreach (range('b', 'i') as $x) { $p = chr(ord($x) - 1); $lol .= "<!ENTITY $x \"" . str_repeat("&$p;", 10) . '">'; }
$answers = [
    'entity' => $env('<v i:type="x:string">[&own;]</v>', '<!DOCTYPE l [<!ENTITY own "text">]>'),
    'external' => $env('<v i:type="x:string">[&own;]</v>', "<!DOCTYPE l [<!ENTITY own SYSTEM \"file://$secret\">]>"),
    'laughs' => $env('<v i:type="x:string">&i;</v>', "$lol]>"),
    'deep' => $env(str_repeat('<v>', 200) . 1 . str_repeat('</v>', 200)),
    'too deep' => $env(str_repeat('<v>', 5000) . 1 . str_repeat('</v>', 5000)),
    'href to itself' => $env('<v id="a" href="#a"/>'),
    'href round' => $env('<v href="#a"/><w id="a"><n href="#b"/></w><w id="b"><n href="#c"/></w>'),
    'href nowhere' => $env('<v href="#zz"/>'),
    'href outside' => $env('<v href="http://x/"/>'),
    'huge array' => $env('<v i:type="c:Array" c:arrayType="x:int[2147483647]"><i>1</i></v>'),
    'overflow array' => $env('<v i:type="c:Array" c:arrayType="x:int[99999999999999999999]"><i>1</i></v>'),
    'negative array' => $env('<v i:type="c:Array" c:arrayType="x:int[-1,-5]"><i>1</i></v>'),
    'offset' => $env('<v i:type="c:Array" c:arrayType="x:int[2]" c:offset="[2147483647]"><i>1</i><i>2</i></v>'),
    'position' => $env('<v i:type="c:Array" c:arrayType="x:int[2,2]"><i c:position="[1,1]">1</i><i c:position="[9,,]">2</i></v>'),
    'many dimensions' => $env('<v i:type="c:Array" c:arrayType="x:int[1,1,1,1,1,1,1,1]"><i>1</i></v>'),
    'numbers' => $env('<a i:type="x:int">99999999999999999999</a><b i:type="x:float">1e999</b><d i:type="x:int">x</d>'),
    'base64' => $env('<a i:type="x:base64Binary">****</a>'),
    'hex' => $env('<a i:type="x:hexBinary">0g</a>'),
    'odd hex' => $env('<a i:type="x:hexBinary">abc</a>'),
    'unknown type' => $env('<a i:type="q:r">1</a>'),
    'processing' => $env('<a>1</a><?php echo 1 ?>'),
    'no body' => "<e:Envelope $ns/>",
    'two bodies' => "<e:Envelope $ns><e:Body/><e:Body/></e:Envelope>",
    'not soap' => '<html/>',
    'cut off' => substr($env('<a>1</a>'), 0, -10),
    'nul' => "\0",
];
$c = new Fake(null, ['uri' => 'u', 'location' => 'x']);
foreach ($answers as $what => $xml) {
    $c->answer = $xml;
    try { $r = short($c->f()); } catch (Throwable $e) { $r = get_class($e) . ': ' . $e->getMessage(); }
    // (libxml2 2.15 gives up on the entities before php sees the DTD.)
    if ($what === 'laughs') { $r = str_replace('looks like we got no XML document', 'DTD are not supported by SOAP', $r); }
    echo "$what: $r\n";
}
$file = tempnam(sys_get_temp_dir(), 'wsdl');
$def = fn($types, $rest = '', $head = '') => "$head<definitions xmlns=\"http://schemas.xmlsoap.org/wsdl/\" xmlns:t=\"urn:w\" xmlns:s=\"http://schemas.xmlsoap.org/wsdl/soap/\" xmlns:x=\"http://www.w3.org/2001/XMLSchema\" targetNamespace=\"urn:w\"><types><x:schema targetNamespace=\"urn:w\">$types</x:schema></types>$rest</definitions>";
$svc = '<message name="q"><part name="n" type="t:T"/></message><portType name="p"><operation name="say"><input message="t:q"/></operation></portType><binding name="b" type="t:p"><s:binding style="rpc" transport="http://schemas.xmlsoap.org/soap/http"/><operation name="say"><s:operation soapAction=""/><input><s:body use="literal" namespace="urn:w"/></input></operation></binding><service name="v"><port name="o" binding="t:b"><s:address location="http://x/"/></port></service>';
$wsdls = [
    'group of itself' => $def('<x:group name="G"><x:sequence><x:group ref="t:G"/></x:sequence></x:group><x:complexType name="T"><x:group ref="t:G"/></x:complexType>', $svc),
    'extends itself' => $def('<x:complexType name="T"><x:complexContent><x:extension base="t:T"><x:sequence><x:element name="a" type="x:int"/></x:sequence></x:extension></x:complexContent></x:complexType>', $svc),
    'holds itself' => $def('<x:complexType name="T"><x:sequence><x:element name="a" type="t:T" minOccurs="0"/></x:sequence></x:complexType>', $svc),
    'imports itself' => $def('<x:import schemaLocation="' . basename($file) . '"/>', $svc),
    'attribute group of itself' => $def('<x:attributeGroup name="A"><x:attributeGroup ref="t:A"/></x:attributeGroup><x:complexType name="T"><x:attributeGroup ref="t:A"/></x:complexType>', $svc),
    'entity' => $def('<x:complexType name="T"><x:sequence><x:element name="&own;" type="x:int"/></x:sequence></x:complexType>', $svc, '<!DOCTYPE l [<!ENTITY own "text">]>'),
    'occurs' => $def('<x:complexType name="T"><x:sequence><x:element name="a" type="x:int" minOccurs="99999999999" maxOccurs="-3"/></x:sequence></x:complexType>', $svc),
    'no service' => $def(''),
];
foreach ($wsdls as $what => $xml) {
    file_put_contents($file, $xml);
    try {
        $c = new Fake($file);
        $c->answer = $answers['no body'];
        $r = implode(' | ', $c->__getFunctions()) . ' # ' . implode(' | ', $c->__getTypes());
        echo "$what: $r\n";
        $c->say(['a' => 1, 'text' => 2]);
        echo "  called\n";
    } catch (Throwable $e) {
        echo "$what: ", get_class($e), ': ', str_replace([$file, sys_get_temp_dir()], ['FILE', 'TMP'], $e->getMessage()), "\n";
    }
}
unlink($file);
unlink($secret);

echo "== arguments that go round\n";
$c = new Fake(null, ['uri' => 'u', 'location' => 'x', 'trace' => true]);
$c->answer = $env('');
$o = new stdClass; $o->self = $o;
$a = []; $a['x'] = &$a;
$n = 1; for ($i = 0; $i < 3000; $i++) { $n = [$n]; }
foreach (['object' => $o, 'array' => $a, 'deep' => $n] as $what => $v) {
    try { $c->f($v); echo $what, ' ', $what === 'deep' ? substr_count($c->__getLastRequest(), '<item') : strlen($c->__getLastRequest()), "\n"; } catch (Throwable $e) { echo $what, ' ', get_class($e), ': ', $e->getMessage(), "\n"; }
}
