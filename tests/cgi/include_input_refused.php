<?php
// The request body is not code while allow_url_include is off.
foreach (['php://input', 'php://filter/resource=php://input', 'php://filter/read=string.toupper/resource=php://input'] as $u) {
    var_dump(@include $u);
}
echo file_get_contents('php://filter/read=string.toupper/resource=php://input'), "\n";
