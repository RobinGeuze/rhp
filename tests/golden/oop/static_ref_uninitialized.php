<?php
// A reference to an uninitialized typed static property.
class A{ static $o; static int $t; static ?int $n; }
try{ $r=&A::$t; }catch(Error $e){ echo $e->getMessage(),"\n"; }
try{ A::$t++; }catch(Error $e){ echo $e->getMessage(),"\n"; }
try{ $q=[&A::$t]; }catch(Error $e){ echo $e->getMessage(),"\n"; }
try{ $f='t'; $q=&A::$$f; }catch(Error $e){ echo $e->getMessage(),"\n"; }
function g(&$x){} try{ g(A::$t); }catch(Error $e){ echo $e->getMessage(),"\n"; }
try{ foreach([1] as A::$t); $r=&A::$t; echo $r,"\n"; }catch(Error $e){ echo $e->getMessage(),"\n"; }
try{ $z=&A::$n; var_dump($z); }catch(Error $e){ echo $e->getMessage(),"\n"; }
