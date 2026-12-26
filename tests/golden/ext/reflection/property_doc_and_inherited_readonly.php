<?php
// Doc comments in the text of properties and constants, and setValue() of an inherited read-only DOM property.
class X {
    /** prop
     * two */
    public $a = 1;
    /** st */ public static $s;
    /** const */ const C = 1;
    function __construct(/** pd */ public int $p = 5, /** nd */ int $q = 1) {}
    /** hk */ public $h { get => 1; }
}
foreach (['a', 's', 'p', 'h'] as $n) echo new ReflectionProperty('X', $n);
echo new ReflectionClassConstant('X', 'C');
echo preg_replace('/@@ .*/', '@@', new ReflectionClass('X'));
$d = new DOMDocument;
class E extends DOMElement {}
foreach ([[$d, 'nodeName'], [$d, 'xmlEncoding'], [new E('a'), 'tagName'], [new DOMElement('a'), 'nodeType'], [Dom\HTMLDocument::createEmpty(), 'nodeName'], [new XMLReader, 'depth']] as [$o, $p]) {
    try { (new ReflectionProperty($o, $p))->setValue($o, 1); } catch (Error $e) { echo $e->getMessage(), "\n"; }
}
class P{ public private(set) int $a=1; public protected(set) int $b=1; } class Q extends P{} $q=new Q;
foreach([['P','a'],['Q','a'],[$q,'a'],['Q','b']] as [$c,$p]) try{ (new ReflectionProperty($c,$p))->setValue($q,2); echo "ok\n"; }catch(Error $e){ echo $e->getMessage(),"\n"; }
foreach((new ReflectionClass('Q'))->getProperties() as $p) try{ $p->setValue($q,2); echo "ok\n"; }catch(Error $e){ echo $e->getMessage(),"\n"; }
class El extends DOMElement{} $r=new El('a');
foreach(['DOMNode','DOMElement','El',$r] as $c) try{ (new ReflectionProperty($c,'nodeName'))->setValue($r,2); echo "ok\n"; }catch(Error $e){ echo $e->getMessage(),"\n"; }
foreach([(new ReflectionClass('El'))->getProperty('tagName'),(new ReflectionClass('DOMElement'))->getProperty('nodeName')] as $p) try{ $p->setValue($r,2); echo "ok\n"; }catch(Error $e){ echo $e->getMessage(),"\n"; }
