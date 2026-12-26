namespace Soap {
final class Url
{
    public function __construct() { throw new \Error("Cannot directly construct Soap\\Url"); }
}

final class Sdl
{
    public function __construct() { throw new \Error("Cannot directly construct Soap\\Sdl"); }
    // to_xml_array()'s copy of a Traversable's elements (no frame in php).
    public static function __elements($it)
    {
        $copy = [];
        foreach ($it as $k => $v) { $copy[$k] = $v; }
        return $copy;
    }
}
}

namespace {
class SoapParam
{
    public string $param_name;
    public mixed $param_data;
    public function __construct(mixed $data, string $name) { __soap('SoapParam::__construct', $this, $data, $name); }
}

class SoapHeader
{
    public string $namespace;
    public string $name;
    public mixed $data = null;
    public bool $mustUnderstand;
    public string|int|null $actor;
    public function __construct(string $namespace, string $name, mixed $data = null, bool $mustUnderstand = false, string|int|null $actor = null) { __soap('SoapHeader::__construct', $this, $namespace, $name, $data, $mustUnderstand, $actor); }
}

class SoapFault extends Exception
{
    public string $faultstring;
    public ?string $faultcode = null;
    public ?string $faultcodens = null;
    public ?string $faultactor = null;
    public mixed $detail = null;
    public ?string $_name = null;
    public mixed $headerfault = null;
    public string $lang = "";
    public function __construct(array|string|null $code, string $string, ?string $actor = null, mixed $details = null, ?string $name = null, mixed $headerFault = null, string $lang = "") { __soap('SoapFault::__construct', $this, $code, $string, $actor, $details, $name, $headerFault, $lang); }
    public function __toString(): string { return __soap('SoapFault::__toString', $this); }
}

class SoapVar
{
    public int $enc_type;
    public mixed $enc_value = null;
    public ?string $enc_stype = null;
    public ?string $enc_ns = null;
    public ?string $enc_name = null;
    public ?string $enc_namens = null;
    public function __construct(mixed $data, ?int $encoding, ?string $typeName = null, ?string $typeNamespace = null, ?string $nodeName = null, ?string $nodeNamespace = null) { __soap('SoapVar::__construct', $this, $data, $encoding, $typeName, $typeNamespace, $nodeName, $nodeNamespace); }
}

class SoapServer
{
    private ?SoapFault $__soap_fault = null;
    public function __construct(?string $wsdl, array $options = []) { __soap('SoapServer::__construct', $this, ...func_get_args()); }
    public function fault(string $code, string $string, string $actor = "", mixed $details = null, string $name = "", string $lang = "") { __soap('SoapServer::fault', $this, ...func_get_args()); }
    public function addSoapHeader(SoapHeader $header) { __soap('SoapServer::addSoapHeader', $this, $header); }
    public function setPersistence(int $mode) { __soap('SoapServer::setPersistence', $this, $mode); }
    public function setClass(string $class, mixed ...$args) { __soap('SoapServer::setClass', $this, $class, ...$args); }
    public function setObject(object $object) { __soap('SoapServer::setObject', $this, $object); }
    public function getFunctions() { return __soap('SoapServer::getFunctions', $this); }
    public function addFunction($functions) { __soap('SoapServer::addFunction', $this, $functions); }
    public function handle(?string $request = null) { __soap('SoapServer::handle', $this, $request); }
    public function __getLastResponse(): ?string { return __soap('SoapServer::__getLastResponse', $this); }
}

class SoapClient
{
    private ?string $uri = null;
    private ?int $style = null;
    private ?int $use = null;
    private ?string $location = null;
    private bool $trace = false;
    private ?int $compression = null;
    private ?Soap\Sdl $sdl = null;
    private $httpsocket = null;
    private ?Soap\Url $httpurl = null;
    private ?string $_login = null;
    private ?string $_password = null;
    private bool $_use_digest = false;
    private ?string $_digest = null;
    private ?string $_proxy_host = null;
    private ?int $_proxy_port = null;
    private ?string $_proxy_login = null;
    private ?string $_proxy_password = null;
    private bool $_exceptions = true;
    private ?string $_encoding = null;
    private ?array $_classmap = null;
    private ?int $_features = null;
    private int $_connection_timeout = 0;
    private $_stream_context = null;
    private ?string $_user_agent = null;
    private bool $_keep_alive = true;
    private ?int $_ssl_method = null;
    private int $_soap_version;
    private ?int $_use_proxy = null;
    private array $_cookies = [];
    private ?array $__default_headers = null;
    private ?SoapFault $__soap_fault = null;
    private ?string $__last_request = null;
    private ?string $__last_response = null;
    private ?string $__last_request_headers = null;
    private ?string $__last_response_headers = null;
    private int $_keep_headers = 0;
    public function __construct(?string $wsdl, array $options = []) { __soap('SoapClient::__construct', $this, ...func_get_args()); }
    public function __call(string $name, array $args) { return __soap('SoapClient::__call', $this, $name, $args); }
    public function __soapCall(string $name, array $args, ?array $options = null, $inputHeaders = null, &$outputHeaders = null)
    {
        return __soap('SoapClient::__soapCall', $this, $name, $args, $options, $inputHeaders, func_num_args() < 5 ? null : [&$outputHeaders]);
    }
    public function __getFunctions() { return __soap('SoapClient::__getFunctions', $this); }
    public function __getTypes() { return __soap('SoapClient::__getTypes', $this); }
    public function __getLastRequest() { return __soap('SoapClient::__getLastRequest', $this); }
    public function __getLastResponse() { return __soap('SoapClient::__getLastResponse', $this); }
    public function __getLastRequestHeaders() { return __soap('SoapClient::__getLastRequestHeaders', $this); }
    public function __getLastResponseHeaders() { return __soap('SoapClient::__getLastResponseHeaders', $this); }
    public function __doRequest(string $request, string $location, string $action, int $version, bool $oneWay = false, ?string $uriParserClass = null) { return __soap('SoapClient::__doRequest', $this, $request, $location, $action, $version, $oneWay, $uriParserClass); }
    public function __setCookie(string $name, ?string $value = null) { __soap('SoapClient::__setCookie', $this, $name, $value); }
    public function __getCookies() { return __soap('SoapClient::__getCookies', $this); }
    public function __setSoapHeaders($headers = null) { return __soap('SoapClient::__setSoapHeaders', $this, $headers); }
    public function __setLocation(?string $location = null) { return __soap('SoapClient::__setLocation', $this, $location); }
}
}
