<?php
// A warning of the module startup is no output of the request:
// tidy.clean_output can still be changed.
var_dump(ob_list_handlers(), ini_set('tidy.clean_output', '0'), ob_get_level());
