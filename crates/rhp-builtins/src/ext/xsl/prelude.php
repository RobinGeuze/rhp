class XSLTProcessor
{
    public bool $doXInclude = false;
    public bool $cloneDocument = false;
    // php's create_object sets both to libxslt's defaults (xsltMaxDepth,
    // xsltMaxVars); its write_property checks them.
    public int $maxTemplateDepth = 3000 { set(mixed $value) { $this->maxTemplateDepth = __xsl_write_property($this, 'maxTemplateDepth', $value); } }
    public int $maxTemplateVars = 15000 { set(mixed $value) { $this->maxTemplateVars = __xsl_write_property($this, 'maxTemplateVars', $value); } }
    public function importStylesheet(object $stylesheet) { return __xsl('XSLTProcessor::importStylesheet', $this, $stylesheet); }
    public function transformToDoc(object $document, ?string $returnClass = null) { return __xsl('XSLTProcessor::transformToDoc', $this, $document, $returnClass); }
    public function transformToUri(object $document, string $uri) { return __xsl('XSLTProcessor::transformToUri', $this, $document, $uri); }
    public function transformToXml(object $document) { return __xsl('XSLTProcessor::transformToXml', $this, $document); }
    public function setParameter(string $namespace, array|string $name, ?string $value = null) { return __xsl('XSLTProcessor::setParameter', $this, $namespace, $name, $value); }
    public function getParameter(string $namespace, string $name) { return __xsl('XSLTProcessor::getParameter', $this, $namespace, $name); }
    public function removeParameter(string $namespace, string $name) { return __xsl('XSLTProcessor::removeParameter', $this, $namespace, $name); }
    public function hasExsltSupport() { return true; }
    public function registerPHPFunctions(array|string|null $functions = null) { return __xsl('XSLTProcessor::registerPHPFunctions', $this, $functions); }
    public function registerPHPFunctionNS(string $namespaceURI, string $name, callable $callable): void { __xsl('XSLTProcessor::registerPHPFunctionNS', $this, $namespaceURI, $name, $callable); }
    public function setProfiling(?string $filename) { return __xsl('XSLTProcessor::setProfiling', $this, $filename); }
    public function setSecurityPrefs(int $preferences) { return __xsl('XSLTProcessor::setSecurityPrefs', $this, $preferences); }
    public function getSecurityPrefs() { return __xsl('XSLTProcessor::getSecurityPrefs', $this); }
}
