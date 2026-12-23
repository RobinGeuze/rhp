<?php
// The socket context options php 8.6 added, stream_socket_sendto() on a
// closed peer, stream_select() on streams without a descriptor.
ob_start(fn ($out) => str_replace([__DIR__ . '/', sys_get_temp_dir()], ['', 'TMP'], $out));
foreach([0,-3,'x',null,2147483648,1.5] as $v) foreach(['so_rcvbuf','so_sndbuf'] as $n){ $c=stream_context_create(['socket'=>[$n=>$v]]); echo $n,' ',json_encode($v),"\n";
 $e=$m=null; var_dump(is_resource(stream_socket_server('tcp://127.0.0.1:0',$e,$m,STREAM_SERVER_BIND|STREAM_SERVER_LISTEN,$c)),$e,$m);
 $e=$m=null; var_dump(is_resource(stream_socket_client('udp://127.0.0.1:9',$e,$m,5,STREAM_CLIENT_CONNECT,$c)),$e,$m); }
// a connection takes all the options, and its data still arrives
$o=stream_context_create(['socket'=>['so_reuseaddr'=>false,'so_keepalive'=>true,'tcp_keepidle'=>9,'tcp_keepintvl'=>8,'tcp_keepcnt'=>7,'so_linger'=>1,'so_rcvbuf'=>20000]]);
$s=stream_socket_server('tcp://127.0.0.1:0',$e,$m,STREAM_SERVER_BIND|STREAM_SERVER_LISTEN,$o); $c=stream_socket_client('tcp://'.stream_socket_get_name($s,false),$e,$m,5,STREAM_CLIENT_CONNECT,$o); $a=stream_socket_accept($s,5); fwrite($c,"hi\n"); var_dump(fgets($a));
[$a,$b]=stream_socket_pair(STREAM_PF_UNIX,STREAM_SOCK_STREAM,0); stream_socket_shutdown($b,STREAM_SHUT_RDWR); // (a child another test forks may hold $b)
fclose($b); var_dump(stream_socket_sendto($a,'x')); foreach(stream_last_errors() as $e) echo $e->code->name,"\n";
// a php://temp stream counts as ready, one of php://memory cannot be waited for
foreach(['php://temp','data:,x'] as $u){ $r=[$f=fopen($u,'r+')]; $w=[$f]; $x=null; var_dump(stream_select($r,$w,$x,0),count($r),count($w)); }
$r=['k'=>fopen('php://memory','r')]; $w=null; try{ stream_select($r,$w,$x,0); }catch(Error $e){echo $e->getMessage(),"\n";}
