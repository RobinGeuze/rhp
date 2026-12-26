<?php
// The WSDL cache's files, objects that outlive what they came from, and
// calls in a loop that must not grow the heap.
error_reporting(E_ALL);
$dir = tempnam(sys_get_temp_dir(), 'sdl');
unlink($dir); mkdir($dir);
$wsdl = "$dir/x.xml";
$make = fn($op) => '<definitions xmlns="http://schemas.xmlsoap.org/wsdl/" xmlns:t="urn:w" xmlns:s="http://schemas.xmlsoap.org/wsdl/soap/" xmlns:x="http://www.w3.org/2001/XMLSchema" targetNamespace="urn:w">
<types><x:schema targetNamespace="urn:w"><x:complexType name="T"><x:sequence><x:element name="id" type="x:int"/><x:element name="tag" type="x:string" minOccurs="0" maxOccurs="unbounded"/></x:sequence><x:attribute name="k" type="x:string" default="dflt"/></x:complexType></x:schema></types>
<message name="q"><part name="n" type="t:T"/></message><message name="a"><part name="return" type="t:T"/></message>
<portType name="p"><operation name="' . $op . '"><input message="t:q"/><output message="t:a"/></operation></portType>
<binding name="b" type="t:p"><s:binding style="rpc" transport="http://schemas.xmlsoap.org/soap/http"/><operation name="' . $op . '"><s:operation soapAction="urn:say"/><input><s:body use="encoded" namespace="urn:w" encodingStyle="http://schemas.xmlsoap.org/soap/encoding/"/></input><output><s:body use="encoded" namespace="urn:w" encodingStyle="http://schemas.xmlsoap.org/soap/encoding/"/></output></operation></binding>
<service name="v"><port name="o" binding="t:b"><s:address location="http://x/"/></port></service></definitions>';
class T { public $id; public $tag; public $k; }
class Handler { function say($t) { $t->id++; $t->tag[] = 'more'; return $t; } function old($t) { return $t; } }
class Local extends SoapClient {
    public ?SoapServer $server = null;
    function __doRequest(string $request, string $location, string $action, int $version, bool $oneWay = false, ?string $uriParserClass = null): ?string {
        ob_start(); $this->server->handle($request); return ob_get_clean();
    }
}
$cached = function () use ($dir) {
    clearstatcache();
    foreach (glob("$dir/wsdl-*") as $f) { printf("  %o %s\n", fileperms($f), is_link($f) ? 'link' : filetype($f)); }
};

echo "== disk\n";
ini_set('soap.wsdl_cache_dir', $dir); ini_set('soap.wsdl_cache_enabled', 1);
file_put_contents($wsdl, $make('old'));
$c = new SoapClient($wsdl, ['cache_wsdl' => WSDL_CACHE_DISK]);
print_r($c->__getFunctions()); $cached();
file_put_contents($wsdl, $make('say')); touch($wsdl, time() - 10);
print_r((new SoapClient($wsdl, ['cache_wsdl' => WSDL_CACHE_DISK]))->__getFunctions());
print_r((new SoapClient($wsdl, ['cache_wsdl' => WSDL_CACHE_NONE]))->__getFunctions());
echo "too old\n";
[$file] = glob("$dir/wsdl-*");
touch($file, time() - 1000000);
print_r((new SoapClient($wsdl, ['cache_wsdl' => WSDL_CACHE_DISK]))->__getFunctions()); $cached();
echo "not a cache file\n";
file_put_contents($file, 'junk');
print_r((new SoapClient($wsdl, ['cache_wsdl' => WSDL_CACHE_DISK]))->__getFunctions()); $cached();
echo "a link\n";
file_put_contents("$dir/victim", 'untouched'); unlink($file); symlink("$dir/victim", $file);
print_r((new SoapClient($wsdl, ['cache_wsdl' => WSDL_CACHE_DISK]))->__getFunctions()); $cached();
echo file_get_contents("$dir/victim"), "\n";

echo "== memory\n";
$c = new SoapClient($wsdl, ['cache_wsdl' => WSDL_CACHE_MEMORY]);
file_put_contents($wsdl, $make('old'));
print_r((new SoapClient($wsdl, ['cache_wsdl' => WSDL_CACHE_MEMORY]))->__getFunctions());
file_put_contents($wsdl, $make('say'));

echo "== what a call returned outlives client and server\n";
$opts = ['cache_wsdl' => WSDL_CACHE_NONE, 'classmap' => ['T' => 'T'], 'features' => SOAP_SINGLE_ELEMENT_ARRAYS, 'trace' => true];
function pair(string $wsdl, array $opts): Local { $c = new Local($wsdl, $opts); $c->server = new SoapServer($wsdl, $opts); $c->server->setObject(new Handler); return $c; }
$c = pair($wsdl, $opts);
$t = new T; $t->id = 1; $t->tag = ['a'];
$r = $c->say($t);
$types = $c->__getTypes();
unset($c); gc_collect_cycles();
var_dump($r); echo $types[0], "\n";

echo "== loops\n";
function steady(string $what, Closure $f): void {
    for ($i = 0; $i < 30; $i++) { $f(); }
    gc_collect_cycles(); $m = memory_get_usage();
    for ($i = 0; $i < 300; $i++) { $f(); }
    gc_collect_cycles(); $d = memory_get_usage() - $m;
    echo $what, ': ', $d < 4096 ? 'steady' : "grew by $d", "\n";
}
$c = pair($wsdl, $opts);
steady('calls', function () use ($c, $t) { $c->say($t); });
steady('clients', function () use ($wsdl, $opts, $t) { pair($wsdl, $opts)->say($t); });
steady('disk cache', function () use ($wsdl) { new SoapClient($wsdl, ['cache_wsdl' => WSDL_CACHE_DISK]); });
steady('faults', function () use ($c) { try { $c->nope(); } catch (SoapFault $e) { } });

unset($c);
array_map('unlink', glob("$dir/*")); rmdir($dir);
