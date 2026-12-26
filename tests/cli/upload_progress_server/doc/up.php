<?php
// The session as the upload left it: times and paths taken out.
session_start();
$show = function ($v) use (&$show) {
    foreach ($v as $k => &$w) {
        if ($k === 'start_time') {
            $w = $w > 1700000000;
        } elseif ($k === 'tmp_name') {
            $w = is_string($w) ? 'path' : $w;
        } elseif (is_array($w)) {
            $w = $show($w);
        }
    }
    return $v;
};
echo strlen(session_id()), ' ', session_id() === ($_COOKIE['PHPSESSID'] ?? '') ? 'kept' : 'new', "\n";
echo json_encode($show($_SESSION)), "\n";
echo json_encode(array_map(fn($f) => [$f['name'], $f['error'], $f['size']], $_FILES)), "\n";
echo json_encode($_POST), "\n";
if (isset($_GET['cancel'])) {
    $_SESSION['progress_k'] = ['cancel_upload' => true];
}
