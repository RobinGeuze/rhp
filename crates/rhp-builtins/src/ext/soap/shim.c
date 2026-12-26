/*
 * What ext/soap cannot do from Rust: the parser context's fields (their
 * layout differs between libxml2 releases) and the calls the library has
 * from one release on. Compiled against the headers of the libxml2 rhp
 * links; see sys.rs for the Rust side.
 */

#include <libxml/parser.h>
#include <libxml/parserInternals.h>
#include <libxml/tree.h>

/* ext/libxml/shim.c: php_libxml_sanitize_parse_ctxt_options */
void rhp_xml_sanitize_parse_ctxt_options(xmlParserCtxtPtr ctxt);

int rhp_soap_libxml_version(void) { return LIBXML_VERSION; }

static void soap_ignorableWhitespace(void *ctx, const xmlChar *ch, int len)
{
}

static void soap_Comment(void *ctx, const xmlChar *value)
{
}

/* soap_xmlParse_ex(). Consumes `ctxt`. */
xmlDocPtr rhp_soap_xmlParse_ex(xmlParserCtxtPtr ctxt)
{
	xmlDocPtr ret;
#if LIBXML_VERSION >= 21300
	xmlCtxtSetOptions(ctxt, XML_PARSE_HUGE | XML_PARSE_NO_XXE | XML_PARSE_NONET | XML_PARSE_NOBLANKS);
#else
	rhp_xml_sanitize_parse_ctxt_options(ctxt);
	ctxt->keepBlanks = 0;
	ctxt->options |= XML_PARSE_HUGE;
#endif
	ctxt->sax->ignorableWhitespace = soap_ignorableWhitespace;
	ctxt->sax->comment = soap_Comment;
	ctxt->sax->warning = NULL;
	ctxt->sax->error = NULL;
	xmlParseDocument(ctxt);
	if (ctxt->wellFormed) {
		ret = ctxt->myDoc;
		if (ret && ret->URL == NULL && ctxt->directory != NULL) {
			ret->URL = xmlCharStrdup(ctxt->directory);
		}
	} else {
		ret = NULL;
		xmlFreeDoc(ctxt->myDoc);
		ctxt->myDoc = NULL;
	}
	xmlFreeParserCtxt(ctxt);
	return ret;
}
