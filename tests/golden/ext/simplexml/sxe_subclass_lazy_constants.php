<?php
// simplexml_load_string() and simplexml_import_dom() evaluate the constant
// expressions of a user subclass before they create an object of it, so an
// autoloader exception surfaces there.
spl_autoload_register(function ($c) {
    echo "autoload $c\n";
    throw new Exception("autoload $c");
});
class MyEl extends SimpleXMLElement {
    const C = Missing::X;
    public static $s = Missing::Y;
    public function hi() { return "hi"; }
}
$dom = new DOMDocument;
$dom->loadXML('<a/>');
foreach ([
    fn() => simplexml_load_string('<a><b>t</b></a>', 'MyEl'),
    fn() => simplexml_load_string('not xml', 'MyEl'),
    fn() => simplexml_import_dom($dom, 'MyEl'),
] as $load) {
    try {
        $load();
        echo "loaded\n";
    } catch (Exception $e) {
        echo get_class($e), ": ", $e->getMessage(), "\n";
    }
}
class Fine extends SimpleXMLElement {
    const C = Later::X;
    public function hi() { return "hi"; }
}
class_alias(get_class(new class { const X = 5; }), 'Later');
$x = simplexml_load_string('<a><b>t</b></a>', 'Fine');
echo get_class($x), " ", $x->hi(), " ", $x->b, " ", Fine::C, "\n";
try {
    echo MyEl::C, "\n";
} catch (Exception $e) {
    echo get_class($e), ": ", $e->getMessage(), "\n";
}
try {
    echo MyEl::$s, "\n";
} catch (Exception $e) {
    echo get_class($e), ": ", $e->getMessage(), "\n";
}
