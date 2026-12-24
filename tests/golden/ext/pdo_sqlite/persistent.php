<?php // Persistent connections, and transactions that end with their object
$f=tempnam(sys_get_temp_dir(), 'pdo');
$p=[PDO::ATTR_PERSISTENT=>true]; $a=new PDO("sqlite:$f",null,null,$p); $a->exec('create table t(a)'); $a->exec('create temp table k(a)');
$b=new PDO("sqlite:$f",null,null,$p); $b->exec('insert into k values(1)'); var_dump($a->query('select count(*) from k')->fetchColumn());
$a->beginTransaction(); $a->exec('insert into t values(1)'); $a=null; var_dump($b->inTransaction()); $b=null;
$a=new PDO("sqlite:$f",null,null,$p); var_dump($a->inTransaction(),$a->query('select count(*) from k')->fetchColumn(),$a->query('select count(*) from t')->fetchColumn());
$a->sqliteCreateFunction('ff',fn()=>5); var_dump($a->query('select ff()')->fetchColumn()); $a=null; $a=new PDO("sqlite:$f",null,null,$p); try { $a->query('select ff()'); } catch(Exception $e){echo $e->getMessage(),"\n";} 
try { $a->setAttribute(PDO::ATTR_STATEMENT_CLASS,['PDOStatement']); } catch(Error|Exception $e){echo $e->getMessage(),"\n";}
$a=$b=null; $n=new PDO("sqlite:$f"); $n->beginTransaction(); $n->exec('insert into t values(2)'); $n=null; $n=new PDO("sqlite:$f"); var_dump($n->query('select count(*) from t')->fetchColumn());
class My extends PDO { function __destruct(){ echo "bye ",$this->query('select count(*) from t')->fetchColumn(),"\n"; } } $m=new My("sqlite:$f",null,null,$p); $m=null; $m=new My("sqlite:$f"); unlink($f);
for($i=0;$i<3;$i++) try { new PDO('sqlite:/nope/x',null,null,$p); } catch(Exception $e){echo $e->getMessage(),"\n";}
