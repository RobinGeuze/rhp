<?php
// HashContext::__serialize() and __unserialize() for every algorithm; the state
// itself is not printed: the padding of some differs between platforms.
ob_start(fn ($s) => str_replace(__FILE__, 'F', $s));
foreach (hash_algos() as $a) {
  foreach ([[], ['a'], [str_repeat('x',63),'yz','q'], [str_repeat("0123456789",50)], [str_repeat('k',144)], [str_repeat('k',136),'x'], [str_repeat('abcdefg',37),str_repeat('hijkl',41),'m']] as $i=>$parts) {
    $h = hash_init($a); foreach ($parts as $p) hash_update($h,$p);
    echo "$a $i ";
    try { $s = serialize($h); echo (function($u){ hash_update($u,'tail'.str_repeat('z',99)); return hash_final($u); })(unserialize($s)), ' '; } catch (Exception $e) { echo $e->getMessage(),' '; }
    hash_update($h,'tail'.str_repeat('z',99)); echo hash_final($h), ' ', hash($a, implode('',$parts).'tail'.str_repeat('z',99)),"\n";
  }
}
$h=hash_init('sha256'); $h->dyn=5; $h->two=6; $u=unserialize(serialize($h)); var_dump($u); var_dump(array_keys($u->__serialize()), $u->__serialize()[4]);
foreach (['md5','snefru256','crc32','SHA256'] as $a) var_dump(hash_init($a));
$h=hash_init('md5'); hash_final($h); foreach ([fn()=>hash_update($h,'x'),fn()=>hash_final($h),fn()=>hash_copy($h),fn()=>hash_update_stream($h,fopen('php://memory','r')),fn()=>hash_update_file($h,'/nonexist'),fn()=>serialize($h),fn()=>$h->__unserialize(hash_init('sha1')->__serialize()),fn()=>hash_final($h),fn()=>serialize(hash_init('md5',1,'k')),fn()=>serialize(hash_init('xxh3')),fn()=>hash_file('md5',"a\0b"),fn()=>hash_update_file(hash_init('md5'),"a\0b"),fn()=>hash_init('md5')->__unserialize([]),fn()=>unserialize('O:11:"HashContext":0:{}'),fn()=>hash_file('nope',"a\0b"),fn()=>hash_file('md5','')] as $i=>$f) { try { echo $i,' '; var_dump($f()); } catch (Throwable $e) { echo get_class($e),': ',$e->getMessage(),"\n"; } }
$f=fopen('php://memory','w+'); fwrite($f,str_repeat('ab',3000)); foreach([0,5,-1,3000,99999] as $l){ rewind($f); $h=hash_init('sha1'); var_dump(hash_update_stream($h,$f,$l),hash_final($h)); }
$good=hash_init('md5')->__serialize(); foreach ([[0,1],[0,''],[1,'x'],[1,1],[2,5],[3,1],[4,1],[2,[]],[2,$good[2]+[99=>1]],[2,array_replace($good[2],[3=>'x'])],[2,array_replace($good[2],[6=>'short'])],[0,'xxh3'],[0,'md2'],[0,'sha384'],[0,'sha3-256'],[4,['q'=>1]]] as [$k,$v]) { $d=$good; $d[$k]=$v; try { $h=(new ReflectionClass('stdClass')); $x=hash_init('md5'); hash_final($x); $x->__unserialize($d); echo hash_final($x),"\n"; } catch (Throwable $e) { echo get_class($e),': ',$e->getMessage(),"\n"; } }
$a=hash_init('sha256',HASH_HMAC,str_repeat('k',200)); hash_update($a,'x'); $b=clone $a; $c=hash_copy($a); hash_update($b,'y'); echo hash_final($a),' ',hash_final($b),' ',hash_final($c),' ',hash_hmac('sha256','x',str_repeat('k',200)),"\n";
foreach ([['xxh3',['seed'=>5]],['xxh32',['seed'=>5]],['xxh64',['seed'=>-5]],['murmur3c',['seed'=>9]],['murmur3f',['seed'=>9]],['murmur3a',['seed'=>-9]],['xxh128',['secret'=>str_repeat('q',200)]]] as [$a,$o]) { $h=hash_init($a,options:$o); hash_update($h,'hello'); hash_update($h,str_repeat('w',77)); $g=clone $h; echo $a,' ',hash_final($h),' ',hash($a,'hello'.str_repeat('w',77),false,$o),' ',hash_final($g),"\n"; }
$h=hash_init('md5'); $n=7; @$h->{'12'}=1; @$h->{'-3'}=2; @$h->{'012'}=3; @$h->r=&$n; $m=$h->__serialize()[4]; foreach ($m as $k=>$v) var_dump($k); echo substr(serialize($h),-60),"\n"; $u=@unserialize(serialize($h)); var_dump($u->{'12'}, $u->{'-3'}, $u->r); $n=8; var_dump($m['r']); foreach ($u->__serialize()[4] as $k=>$v) var_dump($k);
