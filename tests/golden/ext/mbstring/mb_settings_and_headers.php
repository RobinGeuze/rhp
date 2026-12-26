<?php
// mb_language, mb_detect_order, mb_get_info, MIME headers, trimming, kana.
foreach ([
    "mb_encode_mimeheader('é b',null)",
    "mb_encode_mimeheader('',null,null)",
    "mb_get_info('x')",
    "mb_trim('  a ')",
    "mb_convert_kana('a','AHKx')",
    "mb_convert_kana('a','Aa')",
    "mb_convert_kana('a','hC')",
    "mb_convert_kana('ｱﾞabc漢','KV')",
    "mb_preferred_mime_name('sjis-win')",
    "mb_get_info()",
    "mb_detect_order(['ASCII','auto'])",
    "mb_detect_order()",
    "mb_language('ja')",
    "mb_detect_order('auto')",
    "mb_detect_order()",
    "mb_get_info('mail_charset')",
    "mb_encode_mimeheader(str_repeat('日本語テキスト ',20))",
    "mb_encode_mimeheader('=?a b c'.str_repeat('日本',30),'UTF-8','Q',\"\\n\",20)",
    "mb_decode_mimeheader('=?ISO-2022-JP?B?GyRCRnxLXBsoQg==?= =?utf-8?Q?a=C3=A9_?=  x')",
    "mb_language('')",
    "mb_language()",
    "mb_ucfirst('ǆabc')",
    "mb_lcfirst('ÉA')",
    "mb_http_input('x')",
    "mb_send_mail(\"a\\0\",'','')",
    "mb_send_mail('a','b','c',['x'])",
    "mb_send_mail('a','b','c',['To'=>'x'])",
    "mb_send_mail('a','b','c',['A'=>1.5])",
    "mb_language()",
] as $c) {
    echo "== $c\n";
    try {
        var_dump(@eval("return $c;"));
    } catch (Throwable $e) {
        echo get_class($e), ': ', $e->getMessage(), "\n";
    }
    if ($e = error_get_last()) {
        echo $e['message'], "\n";
        error_clear_last();
    }
}
