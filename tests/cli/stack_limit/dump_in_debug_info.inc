<?php
// Dumps started by user code share the limit.
class R { function __debugInfo(): array { ob_start(); var_dump(new R); ob_end_clean(); return []; } }
var_dump(new R);
