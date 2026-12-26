<?php
// constant() with a NUL in the name.
try { constant("a\0b"); } catch (Error $e) { echo json_encode($e->getMessage()),"\n"; }
class U{} try { constant("U::a\0b"); } catch (Error $e) { echo json_encode($e->getMessage()),"\n"; }
try { constant("Nope\0x::a"); } catch (Error $e) { echo json_encode($e->getMessage()),"\n"; }
