<?php
// SQLite3::query() and querySingle() run every statement of the string when
// the result is not used.
ob_start(fn ($out) => str_replace(__DIR__ . '/', '', $out));
$db=new SQLite3(':memory:');
$db->query('create table t(a)');
$db->query('insert into t values(1);insert into t values(2)');
$r=$db->query('insert into t values(3);insert into t values(4)');
$db->querySingle('insert into t values(5);insert into t values(6)');
var_dump($db->querySingle('select count(*) from t'));
$db->query('nope'); $db->querySingle('nope');
$r=$db->query('nope');
foreach([1] as $x) $db?->query('insert into t values(7);insert into t values(8)');
array_map([$db,'query'],['insert into t values(5);insert into t values(6)']);
call_user_func([$db,'query'],'insert into t values(5);insert into t values(6)');
$db->query(...['insert into t values(5);insert into t values(6)']);
$m='query'; $db->$m('insert into t values(5);insert into t values(6)');
$db->query('insert into t values(5);insert into t values(6)') && 1;
function f($db){ return $db->query('insert into t values(5);insert into t values(6)'); } f($db);
$f=[$db,'query']; $f('insert into t values(5);insert into t values(6)');
class X extends SQLite3 { function query($q): SQLite3Result|false { return parent::query($q);} } 
$db->exec('create table u(a)'); var_dump($db->querySingle('select count(*) from t'));
$x=new X(':memory:'); $x->exec('create table t(a)'); $x->query('insert into t values(5);insert into t values(6)'); var_dump($x->querySingle('select count(*) from t'));
$q=[1,2,3]; array_splice($q,0,1); var_dump($q);
