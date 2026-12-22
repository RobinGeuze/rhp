<?php
// Only the case asked for is evaluated: not its siblings, not the enum's
// constants, and without the deprecation of a use.
enum E: string {
    #[Deprecated] case A = 'a';
    case B = self::X;
    case D = Nope::Q;
    const X = 'x';
    #[Deprecated] const Z = self::A;
}
var_dump(unserialize('a:2:{i:0;E:3:"E:A";i:1;E:3:"E:B";}'));
try { unserialize('E:3:"E:D";'); } catch (Error $e) { echo $e->getMessage(), "\n"; }
enum F: string { case A = 'a'; case B = 'b'; case C = 'c'; }
$c = unserialize('E:3:"F:C";');
var_dump(new stdClass, F::from('a'));
