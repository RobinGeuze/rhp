<?php
// A function of a SoapServer that runs out of memory: the fault tells what it
// printed, no more of the script runs but its shutdown functions, and the
// exit status is that of a fatal error.
register_shutdown_function(function () { echo "\nshutdown: ", error_get_last()['message'], "\n", ob_get_level(), "\n"; });
class Service {
    function fill() { ini_set('memory_limit', '20M'); $a = []; while (true) { $a[] = str_repeat('x', 100000); } }
    function printed() { echo 'printed'; ob_start(); echo 'inner'; ob_end_flush(); $this->fill(); }
    function buffered() { echo 'outer'; ob_start(); echo 'inner'; $this->fill(); }
    function caught() { try { $this->fill(); } catch (Throwable) { echo 'caught'; } finally { echo 'finally'; } }
}
$options = ['uri' => 'urn:u'];
$call = $argv[1];
if ($call === 'silent') { $options['send_errors'] = false; $call = 'printed'; }
if ($call === 'argument') {
    $options['typemap'] = [['type_ns' => 'urn:q', 'type_name' => 'q', 'from_xml' => fn() => (new Service)->fill()]];
}
$s = new SoapServer(null, $options);
$s->setClass('Service');
$s->handle('<E:Envelope xmlns:E="http://schemas.xmlsoap.org/soap/envelope/" xmlns:i="http://www.w3.org/2001/XMLSchema-instance" xmlns:q="urn:q"><E:Body><m:' . $call . ' xmlns:m="urn:u"><p i:type="q:q">1</p></m:' . $call . '></E:Body></E:Envelope>');
echo "\nafter handle()\n";
