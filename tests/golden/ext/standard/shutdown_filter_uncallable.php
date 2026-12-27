<?php
class foo { public $stream; }
class bar extends php_user_filter { function onClose(): void { echo "bar close\n"; } }
stream_filter_register("f", "foo"); stream_filter_register("b", "bar");
$a=fopen('php://memory','w'); @stream_filter_append($a,'f');
$b=fopen('php://memory','w'); @stream_filter_append($b,'b');
$c=fopen('php://memory','w'); @stream_filter_append($c,'f');
echo "end\n";
