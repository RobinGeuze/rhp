<?php
// The same with traits, whose code reports in the file of the class that uses it.
ob_start(fn ($out) => str_replace(__DIR__ . "/", "", $out));
class T { function __construct() { debug_print_backtrace(); echo $u; } }
include 'constexpr_default_sites.inc';
class U {
   use Tr;
}
(new U)->m();
try { (new U)->n(); } catch (Error $e) { echo $e->getLine(), basename($e->getFile()), "\n", $e->getTraceAsString(), "\n"; }
class U2 { use Tr2; }
try { echo U2::G; } catch (Error $e) { echo $e->getLine(), basename($e->getFile()), "\n", $e->getTraceAsString(), "\n"; }
try { echo U2::C; } catch (Error $e) { echo $e->getLine(), basename($e->getFile()), "\n", $e->getTraceAsString(), "\n"; }
class V { function a(int $x =
   PHP_VERSION) {}
  function b(
    #[SensitiveParameter]
    int
     $y = self::class .
      PHP_EOL
      . "x") {}
}
foreach (['a','b'] as $m) try { (new V)->$m(); } catch (Error $e) { echo $e->getMessage(), $e->getLine(), basename($e->getFile()), "\n", $e->getTraceAsString(), "\n"; }
function ctr(&$x = new T, $b = [1][3]) { echo $b; yield 1; }
foreach(ctr() as $x);
