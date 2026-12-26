<?php
// The callback's exception is reported as a warning; what its __toString()
// throws stays pending.
class F extends Exception { public function __toString(): string { throw new RuntimeException('inner'); } }
error_reporting(E_ALL & ~E_DEPRECATED);
assert_options(ASSERT_CALLBACK, function () { throw new F('first'); });
assert(false);
echo "not reached\n";
