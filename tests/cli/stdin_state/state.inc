<?php
// The end and the read buffer of STDIN as its meta data gives them.
function state()
{
    $m = stream_get_meta_data(STDIN);
    echo json_encode([$m['eof'], $m['unread_bytes'], feof(STDIN), ftell(STDIN)]), "\n";
}
state();
var_dump(fgets(STDIN));
state();
var_dump(fread(STDIN, 2));
state();
var_dump(stream_get_contents(STDIN));
state();
var_dump(fgets(STDIN));
state();
var_dump(fseek(STDIN, 1));
state();
var_dump(fread(STDIN, 3));
state();

// Without a read buffer the descriptor is where the reads ended.
rewind(STDIN);
var_dump(stream_set_read_buffer(STDIN, 0));
var_dump(fread(STDIN, 1), fread(STDIN, 2));
state();
var_dump(stream_get_contents(fopen('php://stdin', 'r')));
