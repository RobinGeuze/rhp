<?php
// getimagesize() of SVG images (ext/libxml/image_svg.c).
set_error_handler(function ($n, $m) { echo "[$n $m]\n"; return true; });
$t = ['<?xml version="1.0"?><svg width="10" height="20px"/>', '<svg width="4cm" height="8"/>   ', '<svg width="4px" height="8px"></svg>', '<svg width="99999999999999999999" height="5000000000"/>', '<svg width="1.5" height="2"/>', '<svg width=" 1" height="2"/>','<svg width="1" height="2 "/>','<!DOCTYPE svg [<!ENTITY a "12">]><svg width="&a;" height="3"/>', ' <svg width="1" height="2"/>','<svg width="1" height="2"><unclosed','<svg width="1"      />', '<svg WIDTH="1" height="2"/>', "\xEF\xBB\xBF<svg width='1' height='2'/>", mb_convert_encoding('<svg width="1" height="2"/>','UTF-16'), '<svg/>', '<!DOCTYPE svg SYSTEM "http://localhost:1/x"><svg width="7" height="2"/>', '<svg width="7" height="2" height="3"/>', '<a:svg width="7" height="2"/>'];
foreach ($t as $x) { echo json_encode($x),"\n"; var_dump(getimagesizefromstring($x, $i)); }
var_dump(libxml_get_errors(), image_type_to_mime_type(IMAGETYPE_SVG), image_type_to_extension(IMAGETYPE_SVG,false), image_type_to_extension(22), image_type_to_mime_type(22));
$f=tempnam(sys_get_temp_dir(),'svg'); file_put_contents($f,$t[1]); var_dump(getimagesize($f)); if (function_exists('exif_imagetype')) var_dump(exif_imagetype($f)); unlink($f);
