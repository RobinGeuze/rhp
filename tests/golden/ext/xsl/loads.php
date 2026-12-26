<?php
// What a transformation reads and writes goes through php's streams, and
// the security preferences decide what it may do at all.
class Mem {
    public static array $files = [];
    public static array $log = [];
    public $context;
    private string $path; private int $pos = 0;
    function stream_open($path, $mode, $options, &$opened) {
        self::$log[] = "$mode $path";
        $this->path = $path;
        if ($mode[0] === 'w') { self::$files[$path] = ''; return true; }
        return isset(self::$files[$path]);
    }
    function stream_read($n) { $r = substr(self::$files[$this->path], $this->pos, $n); $this->pos += strlen($r); return $r; }
    function stream_write($d) { self::$files[$this->path] .= $d; return strlen($d); }
    function stream_eof() { return $this->pos >= strlen(self::$files[$this->path]); }
    function stream_stat() { return []; }
    function url_stat() { return []; }
    function stream_close() {}
    function stream_flush() { return true; }
}
stream_wrapper_register('mem', 'Mem');
const XSL = 'version="1.0" xmlns:xsl="http://www.w3.org/1999/XSL/Transform"';
function doc(string $xml, string $uri = ''): DOMDocument { $d = new DOMDocument; $d->loadXML($xml); if ($uri) { $d->documentURI = $uri; } return $d; }
function out(mixed $v): void {
    if (Mem::$log) { echo implode("\n", Mem::$log), "\n"; Mem::$log = []; }
    var_dump($v);
}
// (A document without a URI has the working directory as its file.)
// libxml2 2.9 and 2.15 word a failed load differently.
function plain(string $msg): string { return preg_replace('/failed to load (?:external entity )?("[^"]*")(?:: No such file or directory)?/', 'failed to load $1', $msg); }
set_error_handler(function ($no, $msg) { echo "[$no] ", plain(str_replace(getcwd(), "CWD", $msg)), "\n"; return true; });

Mem::$files['mem://a/inc.xsl'] = '<xsl:stylesheet ' . XSL . '><xsl:template match="i">inc:<xsl:value-of select="."/></xsl:template></xsl:stylesheet>';
Mem::$files['mem://a/data.xml'] = '<d><i>from data</i></d>';

echo "-- include and document()\n";
$sheet = doc('<xsl:stylesheet ' . XSL . '><xsl:output method="text"/><xsl:include href="inc.xsl"/><xsl:template match="/"><xsl:apply-templates select="document(\'data.xml\', /)//i"/>;<xsl:apply-templates select="document(\'mem://a/data.xml\')//i"/></xsl:template></xsl:stylesheet>', 'mem://a/main.xsl');
$p = new XSLTProcessor;
out($p->importStylesheet($sheet));
out($p->transformToXml(doc('<r/>', 'mem://a/r.xml')));

echo "-- a missing include and document\n";
out($p->importStylesheet(doc('<xsl:stylesheet ' . XSL . '><xsl:include href="mem://a/none.xsl"/></xsl:stylesheet>')));
$p->importStylesheet(doc('<xsl:stylesheet ' . XSL . '><xsl:output method="text"/><xsl:template match="/">[<xsl:value-of select="count(document(\'mem://a/none.xml\'))"/>]</xsl:template></xsl:stylesheet>'));
out($p->transformToXml(doc('<r/>')));

echo "-- writes\n";
$w = doc('<xsl:stylesheet ' . XSL . ' extension-element-prefixes="e" xmlns:e="http://exslt.org/common"><xsl:template match="/"><e:document href="mem://a/side.xml" method="xml"><side/></e:document><main/></xsl:template></xsl:stylesheet>');
$p->importStylesheet($w);
out($p->getSecurityPrefs());
out($p->transformToXml(doc('<r/>')));
out($p->setSecurityPrefs(XSL_SECPREF_NONE));
out($p->transformToXml(doc('<r/>')));
out(Mem::$files['mem://a/side.xml'] ?? null);
out($p->transformToUri(doc('<r/>'), 'mem://a/out.xml'));
out(Mem::$files['mem://a/out.xml']);
out($p->transformToUri(doc('<r/>'), 'nosuch://a/out.xml'));

echo "-- reads forbidden\n";
$p->importStylesheet($sheet);
$p->setSecurityPrefs(XSL_SECPREF_READ_FILE | XSL_SECPREF_READ_NETWORK);
out($p->transformToXml(doc('<r/>', 'mem://a/r.xml')));
out($p->setSecurityPrefs(XSL_SECPREF_DEFAULT));

echo "-- the entity loader sees document() and include\n";
libxml_set_external_entity_loader(function ($public, $system, $context) {
    echo "loader: ", json_encode([$public, $system]), "\n";
    return str_contains($system, 'data') ? Mem::$files['mem://a/data.xml'] === '' ? null : 'mem://a/data.xml' : null;
});
$p->importStylesheet(doc('<xsl:stylesheet ' . XSL . '><xsl:output method="text"/><xsl:template match="/">[<xsl:value-of select="document(\'other:data\')//i"/>]</xsl:template></xsl:stylesheet>'));
out($p->transformToXml(doc('<r/>')));
libxml_set_external_entity_loader(null);

echo "-- an exception in the wrapper of a document()\n";
class Bad extends Mem { function stream_open($path, $mode, $options, &$opened) { throw new RuntimeException("no $path"); } }
stream_wrapper_register('bad', 'Bad');
$p->importStylesheet(doc('<xsl:stylesheet ' . XSL . '><xsl:output method="text"/><xsl:template match="/">[<xsl:value-of select="document(\'bad://x\')//i"/>]</xsl:template></xsl:stylesheet>'));
try { out($p->transformToXml(doc('<r/>'))); } catch (RuntimeException $e) { echo get_class($e), ': ', $e->getMessage(), "\n"; }

echo "-- profiling\n";
$dir = sys_get_temp_dir() . '/rhp_xsl_' . getmypid();
mkdir($dir);
$p->setProfiling("$dir/profile.txt");
$p->importStylesheet(doc('<xsl:stylesheet ' . XSL . '><xsl:template name="t"/><xsl:template match="/"><a/></xsl:template></xsl:stylesheet>'));
out($p->transformToXml(doc('<r/>')));
out(filesize("$dir/profile.txt") > 100);
ini_set('open_basedir', $dir);
$p->setProfiling(dirname($dir) . '/elsewhere.txt');
set_error_handler(function ($no, $msg) { echo "[$no] ", substr($msg, 0, strpos($msg, '. File(')), "\n"; return true; });
out($p->transformToXml(doc('<r/>')));
$p->setProfiling(null);
set_error_handler(function ($no, $msg) use ($dir) { echo "[$no] ", str_replace(dirname($dir), 'TMP', preg_replace('/rhp_xsl_\d+/', 'DIR', plain($msg))), "\n"; return true; });
$p->importStylesheet(doc('<xsl:stylesheet ' . XSL . '><xsl:output method="text"/><xsl:template match="/">[<xsl:value-of select="document(\'/etc/hosts.xml\')"/>]</xsl:template></xsl:stylesheet>'));
$p->transformToXml(doc('<r/>'));
unlink("$dir/profile.txt");
rmdir($dir);
