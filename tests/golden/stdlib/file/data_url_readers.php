<?php
// data: URLs, php://output and a directory for the readers that open by name.
set_error_handler(function ($n, $m) { echo "  [$m]\n"; return true; });
$d=new DOMDocument;
var_dump($d->load('data:text/xml,<a>1</a>'), $d->saveXML());
var_dump((string)simplexml_load_file('data:,<a>2</a>'));
$r=new XMLReader;
var_dump($r->open('data:,<a>3</a>'),$r->read(),$r->name);
var_dump($d->load('data:nocomma'));
var_dump(simplexml_load_file('php://output'));
var_dump(getimagesize('php://output'), getimagesize('.'), get_meta_tags('data:text/html,<meta name="a.b" content="c d"><meta name=x content=y></head>'), get_meta_tags('.'), get_meta_tags('php://output'));
