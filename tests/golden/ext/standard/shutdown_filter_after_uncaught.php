<?php
class up extends php_user_filter { function filter($in,$out,&$c,bool $closing): int { while($b=stream_bucket_make_writeable($in)){ $b->data=strtoupper($b->data); $c+=strlen($b->data); stream_bucket_append($out,$b);} if($closing) echo "closing\n"; return PSFS_PASS_ON; } }
stream_filter_register("up","up"); $a=fopen('php://output','w'); stream_filter_append($a,'up'); fwrite($a,"abc\n");
ini_set("display_errors", "0"); // the message has the path
try { undefined_fn(); } finally { echo "end\n"; }
