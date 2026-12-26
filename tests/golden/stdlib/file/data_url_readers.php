<?php
// data: URLs, php://output and a directory for the readers that open by name.
// libxml2 2.9 and later releases word a failed load differently (the texts: tools/rhp-difftest/tests/libxml.rs).
set_error_handler(function ($n, $m) { echo "  [", preg_replace('/failed to load external entity ("[^"]*")/', 'failed to load $1: No such file or directory', $m), "]\n"; return true; });
$d=new DOMDocument;
var_dump($d->load('data:text/xml,<a>1</a>'), $d->saveXML());
var_dump((string)simplexml_load_file('data:,<a>2</a>'));
$r=new XMLReader;
var_dump($r->open('data:,<a>3</a>'),$r->read(),$r->name);
var_dump($d->load('data:nocomma'));
// (Newer releases report the unreadable stream first.)
libxml_use_internal_errors(true); var_dump(simplexml_load_file('php://output'), libxml_get_last_error()->message); libxml_use_internal_errors(false);
var_dump(getimagesize('php://output'), getimagesize('.'), get_meta_tags('data:text/html,<meta name="a.b" content="c d"><meta name=x content=y></head>'), get_meta_tags('.'), get_meta_tags('php://output'));
