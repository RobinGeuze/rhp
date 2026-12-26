<?php
// The object a constant holds is written through its properties.
set_error_handler(function ($n, $m, $f, $l) { echo "[$m] ", basename($f), ":$l
"; return true; });
const O = new stdClass; const BB = [new stdClass]; class K { const P = O; const ARR = BB; static function t() { self::P->st = 1; static::P->st++; } }
function inc(&$x) { $x = 7; } function val($x) { var_dump($x); }
inc(O->r1); inc(K::P->r2['a']['b']); val(O->nope ?? 'd'); val(O->nope); K::t(); (O)->par = 1; \O->fq = 2;
K::ARR[0]->in = 3; $k = 'K'; $k::P->dyn = 4; K::{'P'}->d2 = 5; $n = 'pp'; O->$n = 6; O->{$n . '2'}[] = 7;
foreach ([1, 2] as O->it) {} foreach ([[3, 4]] as [O->i1, O->i2]) {} foreach ([1] as O->k => $v) {}
foreach (O->pp2 as &$z) $z++; unset($z);
[O->s1, O->s2] = [O->s2 ?? 2, 1]; $arr = [1, 2]; [$a, &O->s3] = $arr; list('k' => O->s4['m']) = ['k' => 3];
O->o = &O->s1; $f = fn() => O->fn = 1; $f(); 
var_dump(O, isset(O->a), isset(O->s4['m']), empty(O->s4['q']));
unset(O->s4['m'], K::P->s1, K::ARR[0]->in); var_dump(O->s4, K::ARR);
sort(O->pp2); array_push(O->pp2, 3); var_dump(O->pp2); preg_match('/a/', 'a', O->m); var_dump(O->m);
try { NULL->x = 1; } catch (Error $e) { echo $e->getMessage(), "\n"; }
try { NULL->x[] = 1; } catch (Error $e) { echo $e->getMessage(), "\n"; }
try { NULL->x->y = 1; } catch (Error $e) { echo $e->getMessage(), "\n"; }
try { NULL->x += 1; } catch (Error $e) { echo $e->getMessage(), "\n"; }
try { $r = &NULL->x; } catch (Error $e) { echo $e->getMessage(), "\n"; }
try { NOPE->x = 1; } catch (Error $e) { echo $e->getMessage(), "\n"; }
try { K::NOPE->x = 1; } catch (Error $e) { echo $e->getMessage(), "\n"; }
O->a = 1; O->b["x"][] = 2; O->c ??= 5; O->c ??= 6; O->a++; ++O->a; O->a .= "z"; K::P->z = 9; unset(O->z);
$q = &O->a; $q = "ref"; var_dump(O->a, O->b, O->c);
