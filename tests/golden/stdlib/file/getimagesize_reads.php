<?php
// getimagesize() and exif_imagetype() read no more of a stream than they need.
$t=sys_get_temp_dir().'/rhp_img_'.getmypid(); 
$f=fopen($t,'w'); fseek($f,300<<20); fwrite($f,'x'); fclose($f);
$mk=function($head)use($t){$f=fopen($t,'c');fwrite($f,$head);fclose($f);};
ini_set('memory_limit','32M'); set_error_handler(function($n,$m){echo "[$m]\n";return true;});
foreach(["GIF89a\3\0\4\0\x91","\xff\xd8\xff\xe0\0\4ab\xff\xc0\0\x11\x08\0\5\0\6\3", "\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\7\0\0\0\x08\x08", "II*\0\x40\0\0\1", "FORM\0\0\0\0ILBMabcd\0\0\0\x01"] as $h){$mk($h);
 echo json_encode(getimagesize($t)),' ',json_encode(exif_imagetype($t)),"\n";}
echo memory_get_peak_usage()<32<<20?"ok\n":"big\n";
unlink($t);
class U{public $context;public $p=0;static $d='';static $log='';function stream_open($a,$m,$o){self::$log.="open $m $o;";return true;}function stream_read($n){self::$log.="read $n;";$r=substr(self::$d,$this->p,$n);$this->p+=strlen($r);return $r;}function stream_eof(){return $this->p>=strlen(self::$d);}function stream_close(){self::$log.='close;';}function stream_seek($o,$w){self::$log.="seek $o $w;";$this->p=$w?$this->p+$o:$o;return true;}function stream_tell(){self::$log.="tell;";return $this->p;}function stream_stat(){self::$log.='stat;';return [];}}
stream_wrapper_register('uw','U');
foreach(["GIF89a\3\0\4\0\x91".str_repeat('a',30000),"\xff\xd8\xff\xe0\x7f\xf4".str_repeat('b',0x7ff2)."\xff\xc0\0\x11\x08\0\5\0\6\3",str_repeat("abc\n",5000)."#define x_width 4\n#define x_height 5\n",'ab'] as $d){U::$d=$d;U::$log='';var_dump(getimagesize('uw://x'));echo U::$log,"\n"; U::$log='';var_dump(exif_imagetype('uw://x'));echo U::$log,"\n";}
