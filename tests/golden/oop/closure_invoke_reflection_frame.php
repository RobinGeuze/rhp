<?php
// ReflectionMethod::invoke() on a closure shows the Closure->__invoke() frame too.
ob_start(fn($b) => str_replace(__DIR__ . '/', '', $b));
$c = function($x) { throw new Exception("x"); };
$m = new ReflectionMethod($c, '__invoke');
try { $m->invoke($c, 1); } catch (Exception $e) { echo $e->getTraceAsString(), "\n"; }
try { $m->invokeArgs($c, [1]); } catch (Exception $e) { echo $e->getTraceAsString(), "\n"; }
try { $c->__invoke(1); } catch (Exception $e) { echo $e->getTraceAsString(), "\n"; }
try { call_user_func([$c,'__invoke'],1); } catch (Exception $e) { echo $e->getTraceAsString(), "\n"; }
