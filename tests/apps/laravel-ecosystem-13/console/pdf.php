<?php

// dompdf: page counts, canvas text, and the objects of an uncompressed file.

require __DIR__.'/boot.php';

use App\Models\Post;
use Barryvdh\DomPDF\Facade\Pdf;

foreach (['a4' => 'portrait', 'letter' => 'landscape'] as $paper => $orientation) {
    $pdf = Pdf::loadView('invoice', ['posts' => Post::orderBy('id')->get()])->setPaper($paper, $orientation);
    $out = preg_replace(['~\(D:\d{14}~', '~/ID\[.*?\]~'], ['(D:<NOW>', '/ID[<ID>]'], $pdf->output(['compress' => 0]));
    section("$paper $orientation", [$pdf->getDomPDF()->getCanvas()->get_page_count(), $pdf->getDomPDF()->getCanvas()->get_width(), strlen($out), sha1($out)]);
    preg_match_all('~BT .*? ET~s', $out, $m);
    section('text operators', implode("\n", array_map(fn ($t) => addcslashes($t, "\0..\37\177..\377"), array_slice($m[0], 0, 12))));
}
$html = '<style>.a{float:left;width:40%;border:2px dashed red}.b{position:absolute;top:200px;transform:rotate(10deg)}ul{list-style:upper-roman}</style>'
    .'<div class="a">float <b>bold</b> <i>it&aacute;lic</i></div><div class="b">abs</div><ul><li>one<li>two</ul><p style="page-break-before:always">second page';
$out = Pdf::loadHTML($html)->output(['compress' => 0]);
section('html', [substr_count($out, "/Type /Page\n"), addcslashes(implode("\n", preg_grep('~^(BT|q|[\d.-]+ [\d.-]+ .* re)~', explode("\n", $out))), "\0..\11\13..\37\177..\377")]);
