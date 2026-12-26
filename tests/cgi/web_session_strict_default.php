<?php
ob_start();
// session.use_strict_mode, cookie_httponly and cookie_samesite as php ships
// them: an id the client made up is replaced, and the new cookie is
// HttpOnly and SameSite=Lax.
foreach (['use_strict_mode', 'cookie_httponly', 'cookie_samesite'] as $k) {
    var_dump(ini_get("session.$k"));
}
ini_set('session.save_path', sys_get_temp_dir());
session_start();
var_dump(session_id() === 'madeupbytheclient0123456789', strlen(session_id()));
foreach (headers_list() as $h) {
    if (str_starts_with($h, 'Set-Cookie:')) { echo preg_replace('/=[0-9a-f]{32}/', '=ID', $h), "\n"; }
}
header_remove('Set-Cookie');
session_destroy();
