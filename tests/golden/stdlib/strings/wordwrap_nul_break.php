<?php
// An existing break is found with strncmp(), which stops at a NUL.
foreach ([["ab\0cd ef\0gh", 3, "\0x"], ["ab\0cd ef\0gh", 3, "\0x", true], ["a\0", 3, "\0xy"], ["a\0b\0", 2, "\0x"], ["aa xb\0c dd xb ee", 4, "xb\0q"], ["aaa\0bbb ccc", 2, "\0"], ["aaa\0bbb ccc", 2, "\0", true], ["a\0\0\0b", 1, "\0\0"]] as $a) {
    echo json_encode(wordwrap(...$a)), "\n";
}
