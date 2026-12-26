<?php
// A constant is evaluated when its value is asked for, not when it is
// reflected; an enum case gets its handle then.
ob_start(fn ($out) => str_replace(__DIR__ . "/", "", $out));
enum E2: string { case A='a'; case B='b'; }
$r = new ReflectionClassConstant(E2::class, 'A'); $v=$r->getValue(); var_dump(spl_object_id($r), spl_object_id($v), spl_object_id(E2::A), $v===E2::A);
$n=new stdClass; var_dump(spl_object_id($n), spl_object_id(E2::B));
class Z { const A = 1; const B = NOPE; protected const C = [1, self::A]; }
enum E: string { case A='a'; case B='b'; const D = self::A; }
enum U { case A; }
trait T { const TC = 5; } class UT { use T; } interface I { const IC = PHP_INT_SIZE; } class II implements I {}
function tr($f) { try { var_dump($f()); } catch (Throwable $e) { echo get_class($e), ': ', $e->getMessage(), ' ', $e->getLine(), "\n"; } }
$r = new ReflectionClassConstant('Z', 'B'); echo $r->getName(), "\n"; tr(fn() => $r->isPublic()); tr(fn() => $r->getValue()); tr(fn() => (string) $r);
$c = new ReflectionClass('Z'); tr(fn() => $c->getConstants()); tr(fn() => $c->getConstants(ReflectionClassConstant::IS_PROTECTED)); tr(fn() => $c->getConstant('A')); tr(fn() => $c->getConstant('no')); tr(fn() => count($c->getReflectionConstants()));
tr(fn() => $c->getReflectionConstant('C')->getValue()); tr(fn() => $c->getReflectionConstant('B')->getAttributes());
tr(fn() => (new ReflectionClass('UT'))->getConstants()); tr(fn() => (new ReflectionClass('T'))->getConstants()); tr(fn() => (new ReflectionClass('II'))->getConstants()); tr(fn() => (new ReflectionClassConstant('UT', 'TC'))->getValue());
tr(fn() => (new ReflectionClassConstant('T', 'TC'))->getValue());
$v = (new ReflectionClassConstant('E', 'A'))->getValue(); var_dump(spl_object_id($v), $v === E::A);
$k = (new ReflectionEnum('E'))->getCase('B'); var_dump($k->getBackingValue(), $k->getValue(), spl_object_id($k), spl_object_id(E::B)); echo $k;
tr(fn() => new ReflectionEnumBackedCase('U', 'A')); tr(fn() => new ReflectionEnumBackedCase('E', 'D')); tr(fn() => (new ReflectionEnum('E'))->getConstants()); tr(fn() => (new ReflectionEnum('E'))->getConstant('D'));
echo new ReflectionEnum('E');
