<?php
// php.ini's [PATH=] and [HOST=] sections: apart from the rest of the file,
// the host's applied to its requests. Another section header does nothing,
// so [plain]'s setting still belongs to the path.
var_dump(ini_get('max_input_vars'), get_cfg_var('max_input_vars'), get_cfg_var('max_input_time'));
var_dump(get_cfg_var('example.com'), get_cfg_var('/does/not/exist'));
