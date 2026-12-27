<?php
// The line of the notice for a returned value: that of the expression php's
// compiler entered last.
set_error_handler(function ($n, $m, $f, $l) { echo "  $m @$l\n"; return true; });
$n = 0;
foreach (explode("\n---\n", file_get_contents(__FILE__, false, null, __COMPILER_HALT_OFFSET__)) as $code) {
    echo ++$n, "\n";
    eval("if (0) {}\n" . trim($code));
}
__halt_compiler();
class D11 { function __construct() { return $this->foo(1,
   2,
   3); } }
---
class D12 { function __construct() { return $a
  ? $b
  : $c; } }
---
class D13 { function __construct() { return new 
  Foo(1,

  function() {

  }); } }
---
class D14 { function __construct() { return "a
  $b
  c"; } }
---
class D15 { function __construct() { return $a
   ->b
   ->c
   ->d(); } }
---
class D16 { function __construct() { return match($a) {
   1 => 2,
   2 => 3,
  }; } }
---
class D17 { function __construct() { return $x = 
   5; } }
---
class D18 { function __construct() { return $x->y = 
   5; } }
---
class D19 { function __construct() { return $a
  && $b; } }
---
class D20 { function __construct() { return isset($a,
    $b); } }
---
class D21 { function __construct() { return (int)
   $a; } }
---
class D22 { function __construct() { return $a[
   1][
   $b]; } }
---
class D23 { function __construct() { return $a
   ?? $b
   ?? 1; } }
---
class D24 { function __construct() { return $a
   instanceof Foo; } }
---
class D25 { function __construct() { return A
   ::$b; } }
---
class D26 { function __construct() { return A
   ::B; } }
---
class D27 { function __construct() { return include
   "foo"; } }
---
class D28 { function __construct() { return [
   $a,
   "x" => $b,
   ]; } }
---
class D29 { function __construct() { return $a
   |> strlen(...); } }
---
class D30 { function __construct() { return throw
   new Exception; } }
---
class D31 { function __construct() { return $i
   ++; } }
---
class D32 { function __construct() { return clone
   $i; } }
---
class D33 { function __construct() { return print
   $i; } }
---
class D34 { function __construct() { return $x[1]
    += 
   $i; } }
---
class D35 { function __construct() { return $x
    += 
   $i; } }
---
class D36 { function __construct() { return $x
    ??= 
   $i; } }
---
class D37 { function __construct() { return [$x,
    $b] = 
   $i; } }
---
class D38 { function __construct() { return $x = &
   $i; } }
---
class D39 { function __construct() { return $x = &
   $i->a
    ->b; } }
---
class D40 { function __construct() { return
   new class {
     function f() {
       return 1;
     }
   }; } }
---
class D41 { function __construct() { return
   static fn() =>
       1
     +
     $x; } }
---
class D42 { function __construct() { return
   strlen(...
   ); } }
---
class D43 { function __construct() { return foo(a: 1,
   b:
     $c); } }
---
class D44 { function __construct() { return foo(...
     $c); } }
---
class D45 { function __construct() { return !
     $c; } }
---
class D46 { function __construct() { return <<<X
  a $b
  c
  X; } }
---
class D47 { function __construct() { return foo
    ( ); } }
---
class D48 { function __construct() { return A::
   foo
    ( ); } }
---
class D49 { function __construct() { return -
   1; } }
---
class D50 { function __construct() { return $a .
   "x" .
   "y"; } }
---
class D51 { function __construct() { return $a ?:
   "x"; } }
---
class D52 { function __construct() { return empty(
   $x); } }
---
class D53 { function __construct() { return exit(
   $x); } }
---
class D54 { function __construct() { return PHP_EOL
   . FOO; } }
---
class D60 { function __construct() { return foo($a,
   $b,
   $c); } }
---
class D61 { function __construct() { return strlen(
   $c); } }
---
class D62 { function __construct() { return `ls
   $c
   x`; } }
---
class D63 { function __construct() { return "a
   {$b
   ->c}"; } }
---
class D64 { function __construct() { return A
   ::f(1,
   2); } }
---
class D65 { function __construct() { return (
   $a
   )->b; } }
---
class D66 { function __construct() { return $a
   ?->b
   ?->c(1
   ); } }
---
class D67 { function __construct() { try {} finally { return [
   1,
   $x
   ]; } } }
