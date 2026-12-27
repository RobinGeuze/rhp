/*
 * What ext/xsl cannot do from Rust: the fields of libxslt's structs, and
 * the printf-style error handler. Compiled against the headers of the
 * libxslt rhp links; see sys.rs for the Rust side.
 */

#include <stdarg.h>
#include <stddef.h>
#include <stdio.h>
#include <string.h>

#include <libxml/xpath.h>
#include <libxml/xpathInternals.h>
#include <libxslt/xsltconfig.h>
#include <libxslt/xsltInternals.h>
#include <libxslt/xsltutils.h>
#include <libxslt/transform.h>
#include <libxslt/extensions.h>
#include <libxslt/security.h>
#include <libxslt/imports.h>
#include <libexslt/exslt.h>

/* ext/libxml/shim.c: php_libxml_error_handler_va and php_libxml_ctx_error */
void rhp_xml_error_handler_va(void *ctx, const char *msg, va_list ap);
void rhp_xml_ctx_error(void *ctx, const char *msg, ...);

/* ---- php_xsl.c's error handler ---- */

/* Tries to output an error message where a part was replaced by another string.
 * Returns true if the search string was found and the error message with replacement was outputted.
 * Return false otherwise. */
static int xsl_try_output_replaced_error_message(void *ctx, const char *msg, const char *search,
		size_t search_len, const char *replace)
{
	const char *msg_replace_location = strstr(msg, search);
	if (msg_replace_location != NULL) {
		rhp_xml_ctx_error(ctx, "%.*s%s%s", (int) (msg_replace_location - msg), msg, replace,
			msg_replace_location + search_len);
		return 1;
	}
	return 0;
}

#define XSL_TRY_OUTPUT_REPLACED_ERROR_MESSAGE(ctx, msg, search, replace) \
	xsl_try_output_replaced_error_message(ctx, msg, "" search, sizeof("" search) - 1, "" replace)

/* We want to output PHP-tailored error messages for some libxslt error messages, such that
 * the errors refer to PHP properties instead of libxslt-specific fields. */
static void xsl_libxslt_error_handler(void *ctx, const char *msg, ...)
{
	va_list args;
	va_start(args, msg);

	if (strcmp(msg, "%s") == 0) {
		/* Adjust error message to be more descriptive */
		const char *msg_arg = va_arg(args, const char *);
		int output = XSL_TRY_OUTPUT_REPLACED_ERROR_MESSAGE(ctx, msg_arg, "xsltMaxDepth (--maxdepth)", "$maxTemplateDepth")
				|| XSL_TRY_OUTPUT_REPLACED_ERROR_MESSAGE(ctx, msg_arg, "maxTemplateVars (--maxvars)", "$maxTemplateVars");

		if (!output) {
			rhp_xml_ctx_error(ctx, "%s", msg_arg);
		}
	} else {
		rhp_xml_error_handler_va(ctx, msg, args);
	}

	va_end(args);
}

/* PHP_MINIT_FUNCTION(xsl): process-wide, once. */
void rhp_xsl_minit(xmlXPathFunction function_string, xmlXPathFunction function_object)
{
	exsltRegisterAll();
	xsltRegisterExtModuleFunction((const xmlChar *) "functionString",
		(const xmlChar *) "http://php.net/xsl", function_string);
	xsltRegisterExtModuleFunction((const xmlChar *) "function",
		(const xmlChar *) "http://php.net/xsl", function_object);
	xsltSetGenericErrorFunc(NULL, xsl_libxslt_error_handler);
}

/* xsltGenericError(xsltGenericErrorContext, msg) */
void rhp_xsl_generic_error(const char *msg)
{
	xsltGenericError(xsltGenericErrorContext, "%s", msg);
}

/* ---- versions and defaults ---- */

int rhp_xsl_libxslt_version(void) { return xsltLibxsltVersion; }
int rhp_xsl_libxml_version(void) { return xsltLibxmlVersion; }
int rhp_xsl_max_depth(void) { return xsltMaxDepth; }
int rhp_xsl_max_vars(void) { return xsltMaxVars; }

/* ---- stylesheets ---- */

xmlDocPtr rhp_xsl_style_doc(xsltStylesheetPtr style) { return style->doc; }

/* ---- transformation contexts ---- */

void rhp_xsl_ctxt_set_private(xsltTransformContextPtr ctxt, void *p) { ctxt->_private = p; }
void *rhp_xsl_ctxt_private(xsltTransformContextPtr ctxt) { return ctxt->_private; }

void rhp_xsl_ctxt_set_limits(xsltTransformContextPtr ctxt, int xinclude, int max_depth, int max_vars)
{
	ctxt->xinclude = xinclude;
	ctxt->maxTemplateDepth = max_depth;
	ctxt->maxTemplateVars = max_vars;
}

/* The document a transformation started with, as xsl_proxy_factory reads
 * it (`ctxt->context->extra` is the transformation context). */
xmlDocPtr rhp_xsl_main_doc(xmlXPathParserContextPtr ctxt)
{
	xsltTransformContextPtr transform_ctxt = (xsltTransformContextPtr) ctxt->context->extra;
	return transform_ctxt->document->doc;
}

/* xsltApplyStripSpaces frees the blank text nodes that xsl:strip-space names,
 * also those php objects stand for (`_private`): php then reads freed memory.
 * Take the latter out of the tree first; their objects own them from then
 * on, as after a remove(). */
void rhp_xsl_keep_stripped(xsltTransformContextPtr ctxt, xmlDocPtr doc)
{
	xmlNodePtr root = xmlDocGetRootElement(doc);
	xmlNodePtr current = root;
	if (root == NULL || !xsltNeedElemSpaceHandling(ctxt)) {
		return;
	}
	while (current != NULL) {
		if (current->type == XML_ELEMENT_NODE && current->children != NULL) {
			if (xsltFindElemSpaceHandling(ctxt, current)) {
				xmlNodePtr child = current->children;
				while (child != NULL) {
					xmlNodePtr next = child->next;
					if (child->type == XML_TEXT_NODE && child->_private != NULL && xsltIsBlank(child->content)) {
						xmlUnlinkNode(child);
					}
					child = next;
				}
			}
			if (current->children != NULL) {
				current = current->children;
				continue;
			}
		}
		while (current != root && current->next == NULL) {
			current = current->parent;
		}
		current = current == root ? NULL : current->next;
	}
}

/* End a transformation early (`exit` in a callback). */
void rhp_xsl_ctxt_stop(xsltTransformContextPtr ctxt) { ctxt->state = XSLT_STATE_STOPPED; }

/* php_xsl_apply_stylesheet's security preferences: `forbid` is a set of
 * php's XSL_SECPREF_* bits. False when libxslt refuses one. */
#define XSL_SECPREF_READ_FILE 2
#define XSL_SECPREF_WRITE_FILE 4
#define XSL_SECPREF_CREATE_DIRECTORY 8
#define XSL_SECPREF_READ_NETWORK 16
#define XSL_SECPREF_WRITE_NETWORK 32

int rhp_xsl_set_security_prefs(xsltTransformContextPtr ctxt, xsltSecurityPrefsPtr prefs, long long forbid)
{
	static const struct {
		long long bit;
		xsltSecurityOption option;
	} options[] = {
		{XSL_SECPREF_READ_FILE, XSLT_SECPREF_READ_FILE},
		{XSL_SECPREF_WRITE_FILE, XSLT_SECPREF_WRITE_FILE},
		{XSL_SECPREF_CREATE_DIRECTORY, XSLT_SECPREF_CREATE_DIRECTORY},
		{XSL_SECPREF_READ_NETWORK, XSLT_SECPREF_READ_NETWORK},
		{XSL_SECPREF_WRITE_NETWORK, XSLT_SECPREF_WRITE_NETWORK},
	};
	int ok = 1;
	for (size_t i = 0; i < sizeof(options) / sizeof(options[0]); i++) {
		if ((forbid & options[i].bit) && 0 != xsltSetSecurityPrefs(prefs, options[i].option, xsltSecurityForbid)) {
			ok = 0;
		}
	}
	if (0 != xsltSetCtxtSecurityPrefs(prefs, ctxt)) {
		ok = 0;
	}
	return ok;
}

/* The sanitized parser defaults with importStylesheet()'s two on top
 * (between PHP_LIBXML_SANITIZE_GLOBALS and PHP_LIBXML_RESTORE_GLOBALS). */
void rhp_xsl_stylesheet_globals(void)
{
	xmlSubstituteEntitiesDefault(1);
	xmlLoadExtDtdDefaultValue = XML_DETECT_IDS | XML_COMPLETE_ATTRS;
}
