<?php
// The reasons for a bad callable end at a NUL byte of the name.
ob_start(fn($b) => str_replace(__DIR__ . '/', '', $b));
class X { function foo(){} }
foreach (["foo\0b", "a\0b::c", ["X","x\0y"], ["X\0z","m"], [new X, "q\0r"], "X::zz\0y"] as $c) {
 try { array_map($c, [1]); } catch (TypeError $e) { echo json_encode($e->getMessage()), "\n"; }
 try { call_user_func($c, [1]); } catch (TypeError $e) { echo json_encode($e->getMessage()), "\n"; }
 try { usort($zz, $c); } catch (TypeError $e) { echo json_encode($e->getMessage()), "\n"; }
 try { $c(1); } catch (Error $e) { echo json_encode($e->getMessage()), "\n"; }
}
