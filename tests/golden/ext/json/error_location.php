<?php
// The location in json_last_error_msg() and JsonException messages, what the
// decoder reports for each malformed text, and which encoder error wins.
function t($j,$d=512,$f=0){ foreach([false,true] as $a){ var_dump(json_decode($j,$a,$d,$f)); echo json_last_error(),' ',json_last_error_msg(),"\n";}
 try{json_decode($j,false,$d,$f|JSON_THROW_ON_ERROR);}catch(JsonException $e){echo $e->getMessage(),' ',$e->getCode(),"\n";}
 if(!$f){var_dump(json_validate($j,$d)); echo json_last_error_msg(),"\n";}}
foreach(['','{','[1,2','[1,}','[1}','{]','{"a":1]',"{\n\t\"a\": tru}",'"abc','"a\\','"a\\u12"','"\\ud800\\u12"','"\\ud800x"','"\\udc00"','[1.x]','[1.]','[1e]','[1e+]','[-]','[-x]','01','1 2',"\"\xff\"","\xff","é\xff","{\"é\": \"日本\" x}","[1,\r\n2,\r3 4]","[1,\r3 4]","[\"a\nb\"]","[\"a\0b\"]","\0","[1]\0","[1]\n\n x",'{"\\u0000a":1}','{"b":2,  "\\u0000a": {"x":[1 , 2 ] }  }','{"\\u0000a":}','{"\\u0000a": tru','{"a" 1}','{"a":1,}','{a:1}','[1 "b\\x"]','[1 "b"]',"[\x01]",'TRUE','truex','nul',"  ","\n","{\"a\":1,\n\"b\"",'[[[1]]]',"\u{feff}[]"] as $j){ echo "== ",addcslashes($j,"\0..\37\177..\377"),"\n"; t($j);}
t('[[1]]',1);t("[\n [{}]]",2);t('{"a":{}}',1);t("\"a\xffb",512,JSON_INVALID_UTF8_IGNORE);t("[\"a\xffb\" x",512,JSON_INVALID_UTF8_SUBSTITUTE);
foreach([[NAN,"\xff"],["\xff",NAN],["a\xff"=>1,"b"=>NAN],[["a\xff"=>1],NAN],(object)["a\xff"=>1,'c'=>INF]] as $v) foreach([0,512,128,640] as $f){var_dump(json_encode($v,$f),json_last_error_msg());}
class J implements JsonSerializable{ public $x=1;function __construct(public $n){} function jsonSerialize():mixed{echo "ser $this->n\n"; $GLOBALS['a'][0]=null; return $this->n==1?$this:[NAN,"z"];} function __destruct(){echo "d$this->n\n";}}
$a=[NAN,new J(4)]; var_dump(json_encode($a), json_last_error_msg());
json_decode('{'); json_encode(1); var_dump(json_last_error_msg());
json_decode('{'); try{json_decode('[',flags:JSON_THROW_ON_ERROR);}catch(Exception $e){} var_dump(json_last_error_msg());
foreach([0,-1,PHP_INT_MAX,PHP_INT_MIN,2147483648] as $d) foreach(['json_encode','json_decode','json_validate'] as $f) try{ var_dump($f('[]',...($f=='json_decode'?[null,$d]:($f=='json_encode'?[0,$d]:[$d]))));}catch(Error $e){echo $e->getMessage(),"\n";}
