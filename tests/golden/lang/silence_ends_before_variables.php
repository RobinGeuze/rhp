<?php
// An exception leaves a frame: its @ ends before its variables are freed.
ob_start(fn ($out) => str_replace(__DIR__ . '/', '', $out));
class D{ function __destruct(){ echo "~", error_reporting(), " "; echo $undef; } }
function t(){ throw new Exception('t'); }
function m(){ $d=new D; @t(); }
try{ m(); }catch(Exception $e){ echo error_reporting(),"\n"; }
function n(){ $d=new D; try{ @t(new D); }finally{ echo "fin ",error_reporting(),"\n"; } }
try{ n(); }catch(Exception $e){ echo error_reporting(),"\n"; }
function o(){ foreach([new D] as $x){ $x=1; @t(new D); } }
try{ o(); }catch(Exception $e){ echo error_reporting(),"\n"; }
