<?php
// The path of an SplFileObject is that of the stream it opened;
// ftruncate(), fscanf() with variables, getPathInfo().
ob_start(fn ($out) => str_replace([__DIR__ . '/', sys_get_temp_dir()], ['', 'TMP'], $out));
// (getFilename() cuts the opened path's length off the name if that is longer)
$dir=sys_get_temp_dir().'/rhp_spl_file_paths'; @mkdir($dir); chdir($dir);
foreach(['php://memory','php://temp','rhp_spl_paths','./rhp_spl_paths'] as $u) foreach([false,true] as $i) foreach(['w+'] as $m){ $f=new SplFileObject($u,$m,$i); echo "$u: "; var_dump(str_replace(getcwd(), "CWD", $f->getPath()),$f->getFilename(),basename((string)$f->getRealPath()),$f->ftruncate(3),(string)$f); print_r($f); }
unlink('rhp_spl_paths'); chdir(__DIR__); rmdir($dir);
set_include_path(dirname(__DIR__));
$f=new SplFileObject('file/spl_file_paths.php','r',true); var_dump($f->getPath()===__DIR__,$f->getFilename(),$f->getRealPath()===__FILE__,$f->getPathInfo());
$g=(new SplFileInfo('spl_file_paths.php'))->openFile(); var_dump($g->getPath(),$g->getPathname(),(bool)$g->getRealPath(),$g->getPathInfo());
$g=new SplTempFileObject; var_dump($g->getPath(),$g->getRealPath(),$g->getPathname());
$f=new SplFileObject("php://memory","r+");$f->fwrite("abc 5\nx 7\nq\n");$f->rewind();
try{var_dump($f->fscanf("%s %d",$a));}catch(Error $e){echo get_class($e),$e->getMessage(),"\n",$e->getTraceAsString(),"\n";} var_dump($f->fscanf("%s %d",$a,$b),$a,$b); var_dump($f->fscanf("%d")); try{ $f->fscanf('%d'); }catch(Exception $e){echo get_class($e),$e->getMessage(),"\n";}
