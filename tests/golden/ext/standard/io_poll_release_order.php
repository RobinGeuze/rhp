<?php
// The order in which watchers, contexts and closed streams let go of what they
// hold, and in which the object handles come back.
use Io\Poll\{Backend, Context, Event, Watcher};
function pair(){ return stream_socket_pair(STREAM_PF_UNIX, STREAM_SOCK_STREAM, 0); }
function z(){ return Time\Duration::fromSeconds(0); }
class D { public $n; function __construct($n) { $this->n = $n; } function __destruct() { echo "~{$this->n}#", spl_object_id($this), ' '; } }
function ids(){ $a=[]; for($i=0;$i<9;$i++) $a[]=new stdClass; foreach($a as $o) echo spl_object_id($o),' '; echo "|\n"; unset($a); }
(function () { $c=new Context(Backend::Poll); [$a,$b]=pair(); $c->add(new StreamPollHandle($a),[Event::Read],1); fclose($a); ids(); })(); echo "\n";
(function () { $c=new Context(Backend::Poll); [$a,$b]=pair(); $c->add(new StreamPollHandle($a),[Event::Read],new D(1)); fclose($a); ids(); })(); echo "\n";
(function () { $c=new Context(Backend::Poll);$c2=new Context(Backend::Poll); [$a,$b]=pair(); $c->add(new StreamPollHandle($a),[Event::Read],1);$c2->add(new StreamPollHandle($a),[Event::Read],new D(2)); fclose($a); ids(); })(); echo "\n";
(function () { $c=new Context(Backend::Poll);$c2=new Context(Backend::Poll); [$a,$b]=pair(); $c->add(new StreamPollHandle($a),[Event::Read],1);$c2->add(new StreamPollHandle($a),[Event::Read],3); fclose($a); ids(); })(); echo "\n";
(function () { $c=new Context(Backend::Poll); [$a,$b]=pair(); $c->add(new StreamPollHandle($a),[Event::Read],1);$c->add(new StreamPollHandle($b),[Event::Read],3); $c=null; ids(); })(); echo "\n";
(function () { $c=new Context(Backend::Poll); [$a,$b]=pair(); $c->add(new StreamPollHandle($b),[Event::Read],new D(1));$c->add(new StreamPollHandle($a),[Event::Read],new D(3)); $c=null; ids(); })(); echo "\n";
(function () { $c=new Context(Backend::Poll); [$a,$b]=pair(); $x=$c->add(new StreamPollHandle($a),[Event::Read],new D(1)); $x->remove(); ids(); $x=null; ids(); })(); echo "\n";
(function () { $c=new Context(Backend::Poll); [$a,$b]=pair(); $x=$c->add(new StreamPollHandle($a),[Event::Read],new D(1)); try{ $c->add(new StreamPollHandle($a),[Event::Read],new D(2)); } catch(Exception $e){ $e=null; } ids(); })(); echo "\n";
(function () { $c=new Context(Backend::Poll); [$a,$b]=pair(); $x=$c->add(new StreamPollHandle($a),[Event::Read],new D(1)); $x=null; $c=null; ids(); })(); echo "\n";
(function () { $c=new Context(Backend::Poll); [$a,$b]=pair(); $x=$c->add(new StreamPollHandle($a),[Event::Read],1); $x=null; $x=$c; $c=null; $x=null; ids(); })(); echo "\n";
