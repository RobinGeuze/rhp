<?php
// parse_ini_file() reads through stream wrappers, not from URLs.
ob_start(fn ($out) => str_replace([__DIR__ . '/', sys_get_temp_dir()], ['', 'TMP'], $out));
function errs(){ foreach (stream_last_errors() as $e) echo "   [", $e->code->name, "|", $e->wrapperName, "|", $e->severity, "|", $e->terminating?'T':'-', "] ", $e->message, "\n"; stream_clear_errors(); }
$ctx = stream_context_create(['stream'=>['error_mode'=>StreamErrorMode::Silent,'error_store'=>StreamErrorStore::All]]);
class I{public $context; static $m=0; public $d="a=1\n[s]\nb=2\n";
 function stream_open($p,$m,$o,&$x){ echo "open $p $m $o\n"; if(self::$m==1) throw new Exception('boo'); return self::$m!=2;}
 function stream_read($n){ $d=$this->d; $this->d=''; return $d;} function stream_eof(){return $this->d==='';} function stream_stat(){return [];} function stream_close(){echo "close\n";} }
stream_wrapper_register('ii','I');
print_r(parse_ini_file('ii://x',true)); 
I::$m=1; try{ var_dump(parse_ini_file('ii://x')); }catch(Exception $e){echo $e->getMessage(),"\n";}
I::$m=2; var_dump(parse_ini_file('ii://x'));
$t=sys_get_temp_dir().'/rhp_ini_wrappers.ini'; file_put_contents($t,"a=1\n[s]\nb=x\n");
foreach(['data:,a=1','php://memory','php://filter/read=string.toupper/resource='.$t,'nope','','foo://x','http://127.0.0.1:1/x','.'] as $u){ echo "== $u\n"; try{ var_dump(parse_ini_file($u)); }catch(Error $e){echo $e->getMessage(),"\n";} }
stream_wrapper_register('ll','I',STREAM_IS_URL); I::$m=0; var_dump(parse_ini_file('ll://x'));
unlink($t);
