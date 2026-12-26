/*
 * The ICU C++ that intl needs and ICU's C API does not offer, as small C
 * functions for the Rust side: MessageFormat's argument types, formatting
 * with named arguments and parsing (php's msgformat_helpers.cpp), and the
 * TimeZone and Calendar objects (php's timezone/ and calendar/). The PHP
 * side of each (argument conversion, errors) stays in Rust.
 *
 * Objects cross as `void *`: a `TimeZone *` or `Calendar *` the caller
 * owns and frees with the matching `_delete`. Strings come back malloc'd
 * (free with rhp_intl_free).
 */

#include <stdlib.h>
#include <string.h>

#include <limits>
#include <memory>
#include <vector>

#include <unicode/basictz.h>
#include <unicode/calendar.h>
#include <unicode/compactdecimalformat.h>
#include <unicode/curramt.h>
#include <unicode/datefmt.h>
#include <unicode/dcfmtsym.h>
#include <unicode/decimfmt.h>
#include <unicode/smpdtfmt.h>
#include <unicode/utf8.h>
#include <unicode/gregocal.h>
#include <unicode/locid.h>
#include <unicode/messagepattern.h>
#include <unicode/msgfmt.h>
#include <unicode/numberformatter.h>
#include <unicode/numberrangeformatter.h>
#include <unicode/numfmt.h>
#include <unicode/rbnf.h>
#include <unicode/strenum.h>
#include <unicode/timezone.h>
#include <unicode/ucal.h>
#include <unicode/udat.h>
#include <unicode/uenum.h>
#include <unicode/umsg.h>
#include <unicode/unum.h>
#include <unicode/uspoof.h>
#include <unicode/ustring.h>

U_NAMESPACE_BEGIN
/* ICU declares MessageFormatAdapter a friend of MessageFormat, as php
 * uses it: a way to its argument types and pattern. */
class MessageFormatAdapter {
public:
	static const Formattable::Type *phpGetArgTypeList(const MessageFormat &m, int32_t &count) {
		return m.getArgTypeList(count);
	}
	static const MessagePattern phpGetMessagePattern(MessageFormat *m) { return m->msgPattern; }
};
U_NAMESPACE_END

using icu::BasicTimeZone;
using icu::Calendar;
using icu::DateFormat;
using icu::Format;
using icu::Formattable;
using icu::GregorianCalendar;
using icu::Locale;
using icu::MessageFormat;
using icu::MessageFormatAdapter;
using icu::MessagePattern;
using icu::NumberFormat;
using icu::RuleBasedNumberFormat;
using icu::StringEnumeration;
using icu::TimeZone;
using icu::UnicodeString;
using icu::number::LocalizedNumberRangeFormatter;

static_assert(Formattable::kDate == 0, "kDate");
static_assert(Formattable::kDouble == 1, "kDouble");
static_assert(Formattable::kLong == 2, "kLong");
static_assert(Formattable::kString == 3, "kString");
static_assert(Formattable::kArray == 4, "kArray");
static_assert(Formattable::kInt64 == 5, "kInt64");
static_assert(Formattable::kObject == 6, "kObject");

static UChar *copy_ustr(const UnicodeString &s, int32_t *len) {
	*len = s.length();
	UChar *p = (UChar *) malloc(sizeof(UChar) * (*len + 1));
	if (p) {
		memcpy(p, s.getBuffer(), sizeof(UChar) * *len);
		p[*len] = 0;
	}
	return p;
}

extern "C" {

void rhp_intl_free(void *p) { free(p); }

/* --- MessageFormat (msgformat_helpers.cpp) ------------------------------ */

/* One argument's type: by number (name NULL) or by name. */
struct rhp_msg_type {
	int32_t number;
	UChar *name;
	int32_t name_len;
	int32_t type;
};

int32_t rhp_msgfmt_uses_named(const void *fmt) {
	return ((const MessageFormat *) fmt)->usesNamedArguments() ? 1 : 0;
}

/* `umsg_format_arg_count`. */
int32_t rhp_msgfmt_arg_count(const void *fmt) {
	int32_t n = 0;
	MessageFormatAdapter::phpGetArgTypeList(*(const MessageFormat *) fmt, n);
	return n;
}

static void push_type(std::vector<rhp_msg_type> &out, int32_t number, const UnicodeString *name, int32_t type) {
	rhp_msg_type t;
	t.number = number;
	t.name = NULL;
	t.name_len = 0;
	if (name) {
		t.name = copy_ustr(*name, &t.name_len);
	}
	t.type = type;
	out.push_back(t);
}

/* `umsg_get_numeric_types` / `umsg_parse_format`: the arguments' types.
 * The count, or -1 with `code` and `msg` (php's intl_errors_set). */
int32_t rhp_msgfmt_arg_types(void *fmt, rhp_msg_type **out, int32_t *code, const char **msg) {
	MessageFormat *mf = (MessageFormat *) fmt;
	std::vector<rhp_msg_type> types;
	*code = U_ZERO_ERROR;
	*msg = NULL;
	if (!mf->usesNamedArguments()) {
		int32_t n = 0;
		const Formattable::Type *t = MessageFormatAdapter::phpGetArgTypeList(*mf, n);
		for (int32_t i = 0; i < n; i++) {
			push_type(types, i, NULL, t[i]);
		}
	} else {
		const MessagePattern mp = MessageFormatAdapter::phpGetMessagePattern(mf);
		int32_t parts_count = mp.countParts();
		for (int32_t i = 0; i < parts_count - 2 && U_SUCCESS((UErrorCode) *code); i++) {
			MessagePattern::Part p = mp.getPart(i);
			if (p.getType() != UMSGPAT_PART_TYPE_ARG_START) {
				continue;
			}
			MessagePattern::Part name_part = mp.getPart(++i);
			int32_t number = -1;
			UnicodeString argName;
			if (name_part.getType() == UMSGPAT_PART_TYPE_ARG_NAME) {
				argName = mp.getSubstring(name_part);
			} else if (name_part.getType() == UMSGPAT_PART_TYPE_ARG_NUMBER) {
				number = name_part.getValue();
				if (number < 0) {
					*code = U_INVALID_FORMAT_ERROR;
					*msg = "Found part with negative number";
					continue;
				}
			} else {
				*code = U_INVALID_FORMAT_ERROR;
				*msg = "Invalid part type encountered";
				continue;
			}
			rhp_msg_type *stored = NULL;
			for (auto &t : types) {
				bool same = number >= 0
					? (t.name == NULL && t.number == number)
					: (t.name != NULL && argName == UnicodeString(t.name, t.name_len));
				if (same) {
					stored = &t;
					break;
				}
			}
			if (!stored) {
				push_type(types, number, number >= 0 ? NULL : &argName, Formattable::kObject);
				stored = &types.back();
			}
			Formattable::Type type = Formattable::kString;
			UMessagePatternArgType argType = p.getArgType();
			if (argType == UMSGPAT_ARG_TYPE_NONE) {
				type = Formattable::kString;
			} else if (argType == UMSGPAT_ARG_TYPE_SIMPLE) {
				MessagePattern::Part type_part = mp.getPart(++i);
				if (type_part.getType() == UMSGPAT_PART_TYPE_ARG_TYPE) {
					UnicodeString typeString = mp.getSubstring(type_part);
#define ASCII_LITERAL(s) UNICODE_STRING(s, sizeof(s)-1)
					if (typeString == ASCII_LITERAL("number")) {
						MessagePattern::Part style_part = mp.getPart(i + 1);
						if (style_part.getType() == UMSGPAT_PART_TYPE_ARG_STYLE) {
							UnicodeString styleString = mp.getSubstring(style_part);
							if (styleString == ASCII_LITERAL("integer")) {
								type = Formattable::kInt64;
							} else {
								type = Formattable::kDouble;
							}
						} else {
							type = Formattable::kDouble;
						}
					} else if ((typeString == ASCII_LITERAL("date")) || (typeString == ASCII_LITERAL("time"))) {
						type = Formattable::kDate;
					} else if ((typeString == ASCII_LITERAL("spellout")) || (typeString == ASCII_LITERAL("ordinal"))
							|| (typeString == ASCII_LITERAL("duration"))) {
						type = Formattable::kDouble;
					}
#undef ASCII_LITERAL
				} else {
					*code = U_PARSE_ERROR;
					*msg = "Expected UMSGPAT_PART_TYPE_ARG_TYPE part following UMSGPAT_ARG_TYPE_SIMPLE part";
					continue;
				}
			} else if (argType == UMSGPAT_ARG_TYPE_PLURAL || argType == UMSGPAT_ARG_TYPE_CHOICE
					|| argType == UMSGPAT_ARG_TYPE_SELECTORDINAL) {
				type = Formattable::kDouble;
			} else {
				type = Formattable::kString;
			}
			if (stored->type != Formattable::kObject && stored->type != type) {
				*code = U_ARGUMENT_TYPE_MISMATCH;
				*msg = "Inconsistent types declared for an argument";
				continue;
			}
			stored->type = type;
		}
	}
	int32_t n = (int32_t) types.size();
	*out = (rhp_msg_type *) malloc(sizeof(rhp_msg_type) * (n ? n : 1));
	if (n) {
		memcpy(*out, types.data(), sizeof(rhp_msg_type) * n);
	}
	if (U_FAILURE((UErrorCode) *code)) {
		return -1;
	}
	return n;
}

void rhp_msgfmt_free_types(rhp_msg_type *t, int32_t n) {
	for (int32_t i = 0; i < n; i++) {
		free(t[i].name);
	}
	free(t);
}

/* Whether the pattern has date subformats `umsg_set_timezone` would set. */
int32_t rhp_msgfmt_has_date_formats(void *fmt) {
	int32_t count = 0;
	const Format **formats = ((MessageFormat *) fmt)->getFormats(count);
	if (formats == NULL) {
		return -1;
	}
	int32_t any = 0;
	for (int i = 0; i < count; i++) {
		if (dynamic_cast<const DateFormat *>(formats[i]) != NULL) {
			any = 1;
		}
	}
	/* php does not free the array either: ICU allocates it with uprv_malloc. */
	return any;
}

/* `umsg_set_timezone`: gives each date subformat a clone of `tz`. */
void rhp_msgfmt_set_timezone(void *fmt, const void *tz) {
	MessageFormat *mf = (MessageFormat *) fmt;
	int32_t count = 0;
	const Format **formats = mf->getFormats(count);
	if (formats == NULL) {
		return;
	}
	for (int i = 0; i < count; i++) {
		DateFormat *df = dynamic_cast<DateFormat *>(const_cast<Format *>(formats[i]));
		if (df != NULL) {
			df->adoptTimeZone(((const TimeZone *) tz)->clone());
		}
	}
}

/* One argument for `format`: its key and its value as `type`. */
struct rhp_msg_arg {
	const UChar *name;
	int32_t name_len;
	int32_t type;
	double d;
	int64_t i;
	const UChar *s;
	int32_t s_len;
};

/* `MessageFormat::format` with named keys; the result malloc'd. */
UChar *rhp_msgfmt_format(void *fmt, const rhp_msg_arg *args, int32_t n, int32_t *out_len, UErrorCode *status) {
	std::vector<Formattable> fargs(n);
	std::vector<UnicodeString> names(n);
	for (int32_t k = 0; k < n; k++) {
		names[k] = UnicodeString(args[k].name, args[k].name_len);
		switch (args[k].type) {
		case Formattable::kString:
			fargs[k].adoptString(new UnicodeString(args[k].s, args[k].s_len));
			break;
		case Formattable::kDouble:
			fargs[k].setDouble(args[k].d);
			break;
		case Formattable::kLong:
			fargs[k].setLong((int32_t) args[k].i);
			break;
		case Formattable::kInt64:
			fargs[k].setInt64(args[k].i);
			break;
		case Formattable::kDate:
			fargs[k].setDate(args[k].d);
			break;
		}
	}
	UnicodeString result;
	((MessageFormat *) fmt)->format(names.empty() ? NULL : &names[0],
		fargs.empty() ? NULL : &fargs[0], n, result, *status);
	if (U_FAILURE(*status)) {
		return NULL;
	}
	return copy_ustr(result, out_len);
}

/* One parsed value. */
struct rhp_msg_parsed {
	int32_t type;
	double d;
	int64_t i;
	UChar *s;
	int32_t s_len;
};

/* `MessageFormat::parse` (umsg_parse_helper); the array malloc'd, each
 * string too. */
rhp_msg_parsed *rhp_msgfmt_parse(const void *fmt, const UChar *src, int32_t len, int32_t *count, UErrorCode *status) {
	UnicodeString s(src, len);
	*count = 0;
	Formattable *fargs = ((const MessageFormat *) fmt)->parse(s, *count, *status);
	if (U_FAILURE(*status)) {
		return NULL;
	}
	rhp_msg_parsed *out = (rhp_msg_parsed *) calloc(*count ? *count : 1, sizeof(rhp_msg_parsed));
	for (int32_t k = 0; k < *count; k++) {
		out[k].type = fargs[k].getType();
		switch (fargs[k].getType()) {
		case Formattable::kDate:
			out[k].d = (double) fargs[k].getDate();
			break;
		case Formattable::kDouble:
			out[k].d = fargs[k].getDouble();
			break;
		case Formattable::kLong:
			out[k].i = fargs[k].getLong();
			break;
		case Formattable::kInt64:
			out[k].i = fargs[k].getInt64();
			break;
		case Formattable::kString: {
			UnicodeString tmp;
			fargs[k].getString(tmp);
			out[k].s = copy_ustr(tmp, &out[k].s_len);
			break;
		}
		default:
			break;
		}
	}
	delete[] fargs;
	return out;
}

/* --- TimeZone (timezone/) ------------------------------------------- */

static UChar *tz_id_of(const UnicodeString &s, int32_t *len) { return copy_ustr(s, len); }

void *rhp_tz_create(const UChar *id, int32_t len) {
	return TimeZone::createTimeZone(UnicodeString(id, len));
}
void *rhp_tz_create_default(void) { return TimeZone::createDefault(); }
const void *rhp_tz_gmt(void) { return TimeZone::getGMT(); }
const void *rhp_tz_unknown(void) { return &TimeZone::getUnknown(); }
void *rhp_tz_clone(const void *tz) { return ((const TimeZone *) tz)->clone(); }
void rhp_tz_delete(void *tz) { delete (TimeZone *) tz; }
int32_t rhp_tz_is_unknown(const void *tz) { return *(const TimeZone *) tz == TimeZone::getUnknown(); }
int32_t rhp_tz_equals(const void *a, const void *b) { return *(const TimeZone *) a == *(const TimeZone *) b; }
UChar *rhp_tz_get_id(const void *tz, int32_t *len) {
	UnicodeString id;
	((const TimeZone *) tz)->getID(id);
	if (id.isBogus()) {
		*len = -1;
		return NULL;
	}
	return tz_id_of(id, len);
}
int32_t rhp_tz_raw_offset(const void *tz) { return ((const TimeZone *) tz)->getRawOffset(); }
int32_t rhp_tz_use_daylight(const void *tz) { return ((const TimeZone *) tz)->useDaylightTime(); }
int32_t rhp_tz_dst_savings(const void *tz) { return ((const TimeZone *) tz)->getDSTSavings(); }
int32_t rhp_tz_has_same_rules(const void *a, const void *b) {
	return ((const TimeZone *) a)->hasSameRules(*(const TimeZone *) b);
}
void rhp_tz_get_offset(const void *tz, double date, int32_t local, int32_t *raw, int32_t *dst, UErrorCode *status) {
	((const TimeZone *) tz)->getOffset((UDate) date, (UBool) local, *raw, *dst, *status);
}
UChar *rhp_tz_display_name(const void *tz, int32_t daylight, int32_t type, const char *locale, int32_t *len) {
	UnicodeString result;
	((const TimeZone *) tz)->getDisplayName((UBool) daylight, (TimeZone::EDisplayType) type,
		Locale::createFromName(locale), result);
	return copy_ustr(result, len);
}
double rhp_cal_now(void) { return Calendar::getNow(); }

int32_t rhp_tz_count_equivalent(const UChar *id, int32_t len) {
	return TimeZone::countEquivalentIDs(UnicodeString(id, len));
}
UChar *rhp_tz_equivalent_id(const UChar *id, int32_t len, int32_t index, int32_t *out_len) {
	const UnicodeString r = TimeZone::getEquivalentID(UnicodeString(id, len), index);
	return copy_ustr(r, out_len);
}
UChar *rhp_tz_canonical_id(const UChar *id, int32_t len, int32_t *is_system, int32_t *out_len, UErrorCode *status) {
	UnicodeString result;
	UBool sys = 0;
	TimeZone::getCanonicalID(UnicodeString(id, len), result, sys, *status);
	*is_system = sys;
	if (U_FAILURE(*status)) {
		return NULL;
	}
	return copy_ustr(result, out_len);
}
int32_t rhp_tz_region(const UChar *id, int32_t len, char *out, int32_t cap, UErrorCode *status) {
	return TimeZone::getRegion(UnicodeString(id, len), out, cap, *status);
}
const char *rhp_tz_data_version(UErrorCode *status) { return TimeZone::getTZDataVersion(*status); }
UChar *rhp_tz_iana_id(const UChar *id, int32_t len, int32_t *out_len, UErrorCode *status) {
	UnicodeString result;
#if U_ICU_VERSION_MAJOR_NUM >= 74
	TimeZone::getIanaID(UnicodeString(id, len), result, *status);
#else
	*status = U_UNSUPPORTED_ERROR;
#endif
	if (U_FAILURE(*status)) {
		return NULL;
	}
	return copy_ustr(result, out_len);
}
UChar *rhp_tz_windows_id(const UChar *id, int32_t len, int32_t *out_len, UErrorCode *status) {
	UnicodeString result;
	TimeZone::getWindowsID(UnicodeString(id, len), result, *status);
	if (U_FAILURE(*status)) {
		return NULL;
	}
	return copy_ustr(result, out_len);
}
UChar *rhp_tz_id_for_windows(const UChar *id, int32_t len, const char *region, int32_t *out_len, UErrorCode *status) {
	UnicodeString result;
	TimeZone::getIDForWindowsID(UnicodeString(id, len), region, result, *status);
	if (U_FAILURE(*status)) {
		return NULL;
	}
	return copy_ustr(result, out_len);
}

static UEnumeration *to_uenum(StringEnumeration *se) {
	if (se == NULL) {
		return NULL;
	}
	UErrorCode status = U_ZERO_ERROR;
	return uenum_openFromStringEnumeration(se, &status);
}
/* kind 0: all, 1: country (arg s), 2: raw offset (arg n) */
UEnumeration *rhp_tz_enum(int32_t kind, const char *s, int32_t n) {
	switch (kind) {
	case 0: return to_uenum(TimeZone::createEnumeration());
	case 1: return to_uenum(TimeZone::createEnumeration(s));
	default: return to_uenum(TimeZone::createEnumeration(n));
	}
}
UEnumeration *rhp_tz_enum_ids(int32_t type, const char *region, const int32_t *offset, UErrorCode *status) {
	StringEnumeration *se = TimeZone::createTimeZoneIDEnumeration((USystemTimeZoneType) type, region, offset, *status);
	if (U_FAILURE(*status)) {
		delete se;
		return NULL;
	}
	return to_uenum(se);
}

/* --- Calendar (calendar/) ------------------------------------------- */

#define CAL(c) ((Calendar *) (c))

void *rhp_cal_create(void *tz, const char *locale, UErrorCode *status) {
	return Calendar::createInstance((TimeZone *) tz, Locale::createFromName(locale), *status);
}
void *rhp_gcal_create(void *tz, const char *locale, UErrorCode *status) {
	GregorianCalendar *g = new GregorianCalendar((TimeZone *) tz, Locale::createFromName(locale), *status);
	if (U_FAILURE(*status)) {
		delete g;
		return NULL;
	}
	return g;
}
/* `GregorianCalendar(y, m, d[, h, i[, s]])` with `n` fields. */
void *rhp_gcal_create_fields(int32_t n, const int32_t *a, UErrorCode *status) {
	GregorianCalendar *g;
	if (n == 3) {
		g = new GregorianCalendar(a[0], a[1], a[2], *status);
	} else if (n == 5) {
		g = new GregorianCalendar(a[0], a[1], a[2], a[3], a[4], *status);
	} else {
		g = new GregorianCalendar(a[0], a[1], a[2], a[3], a[4], a[5], *status);
	}
	return g;
}
int32_t rhp_cal_is_gregorian(const void *c) {
	return ((const Calendar *) c)->getDynamicClassID() == GregorianCalendar::getStaticClassID();
}
void rhp_cal_delete(void *c) { delete CAL(c); }
void *rhp_cal_clone(const void *c) { return ((const Calendar *) c)->clone(); }
void rhp_cal_adopt_tz(void *c, void *tz) { CAL(c)->adoptTimeZone((TimeZone *) tz); }
const void *rhp_cal_get_tz(const void *c) { return &((const Calendar *) c)->getTimeZone(); }

/* 0 get, 1 actual max, 2 actual min, 3 greatest min, 4 least max, 5 max, 6 min */
int32_t rhp_cal_field_op(void *c, int32_t op, int32_t field, UErrorCode *status) {
	UCalendarDateFields f = (UCalendarDateFields) field;
	switch (op) {
	case 0: return CAL(c)->get(f, *status);
	case 1: return CAL(c)->getActualMaximum(f, *status);
	case 2: return CAL(c)->getActualMinimum(f, *status);
	case 3: return CAL(c)->getGreatestMinimum(f);
	case 4: return CAL(c)->getLeastMaximum(f);
	case 5: return CAL(c)->getMaximum(f);
	default: return CAL(c)->getMinimum(f);
	}
}
double rhp_cal_get_time(void *c, UErrorCode *status) { return CAL(c)->getTime(*status); }
void rhp_cal_set_time(void *c, double t, UErrorCode *status) { CAL(c)->setTime((UDate) t, *status); }
void rhp_cal_add(void *c, int32_t field, int32_t amount, UErrorCode *status) {
	CAL(c)->add((UCalendarDateFields) field, amount, *status);
}
void rhp_cal_roll(void *c, int32_t field, int32_t amount, UErrorCode *status) {
	CAL(c)->roll((UCalendarDateFields) field, amount, *status);
}
/* `set` with `n` values: (field, value), or 3, 5 or 6 date fields. */
void rhp_cal_set(void *c, int32_t n, const int32_t *a) {
	if (n == 2) {
		CAL(c)->set((UCalendarDateFields) a[0], a[1]);
	} else if (n == 3) {
		CAL(c)->set(a[0], a[1], a[2]);
	} else if (n == 5) {
		CAL(c)->set(a[0], a[1], a[2], a[3], a[4]);
	} else {
		CAL(c)->set(a[0], a[1], a[2], a[3], a[4], a[5]);
	}
}
/* 0 after, 1 before, 2 equals */
int32_t rhp_cal_cmp(void *c, const void *o, int32_t op, UErrorCode *status) {
	const Calendar &w = *(const Calendar *) o;
	switch (op) {
	case 0: return CAL(c)->after(w, *status);
	case 1: return CAL(c)->before(w, *status);
	default: return CAL(c)->equals(w, *status);
	}
}
int32_t rhp_cal_is_equivalent(const void *c, const void *o) {
	return ((const Calendar *) c)->isEquivalentTo(*(const Calendar *) o);
}
void rhp_cal_clear(void *c, int32_t field) {
	if (field < 0) {
		CAL(c)->clear();
	} else {
		CAL(c)->clear((UCalendarDateFields) field);
	}
}
int32_t rhp_cal_field_difference(void *c, double when, int32_t field, UErrorCode *status) {
	return CAL(c)->fieldDifference((UDate) when, (UCalendarDateFields) field, *status);
}
int32_t rhp_cal_day_of_week_type(void *c, int32_t dow, UErrorCode *status) {
	return CAL(c)->getDayOfWeekType((UCalendarDaysOfWeek) dow, *status);
}
int32_t rhp_cal_weekend_transition(void *c, int32_t dow, UErrorCode *status) {
	return CAL(c)->getWeekendTransition((UCalendarDaysOfWeek) dow, *status);
}
int32_t rhp_cal_first_day_of_week(void *c, UErrorCode *status) { return CAL(c)->getFirstDayOfWeek(*status); }
void rhp_cal_set_first_day_of_week(void *c, int32_t dow) { CAL(c)->setFirstDayOfWeek((UCalendarDaysOfWeek) dow); }
/* The locale's name into `buf` (`cap` bytes, NUL-terminated). */
void rhp_cal_get_locale(void *c, int32_t type, char *buf, int32_t cap, UErrorCode *status) {
	Locale l = CAL(c)->getLocale((ULocDataLocaleType) type, *status);
	strncpy(buf, l.getName(), cap - 1);
	buf[cap - 1] = 0;
}
int32_t rhp_cal_minimal_days(void *c) { return CAL(c)->getMinimalDaysInFirstWeek(); }
void rhp_cal_set_minimal_days(void *c, int32_t n) { CAL(c)->setMinimalDaysInFirstWeek((uint8_t) n); }
const char *rhp_cal_type(const void *c) { return ((const Calendar *) c)->getType(); }
int32_t rhp_cal_in_daylight(void *c, UErrorCode *status) { return CAL(c)->inDaylightTime(*status); }
int32_t rhp_cal_is_lenient(void *c) { return CAL(c)->isLenient(); }
void rhp_cal_set_lenient(void *c, int32_t l) { CAL(c)->setLenient((UBool) l); }
int32_t rhp_cal_is_set(void *c, int32_t field) { return CAL(c)->isSet((UCalendarDateFields) field); }
int32_t rhp_cal_is_weekend(void *c) { return CAL(c)->isWeekend(); }
int32_t rhp_cal_is_weekend_at(void *c, double date, UErrorCode *status) { return CAL(c)->isWeekend((UDate) date, *status); }
/* 0 repeated, 1 skipped */
int32_t rhp_cal_wall_time(void *c, int32_t which) {
	return which == 0 ? CAL(c)->getRepeatedWallTimeOption() : CAL(c)->getSkippedWallTimeOption();
}
void rhp_cal_set_wall_time(void *c, int32_t which, int32_t option) {
	if (which == 0) {
		CAL(c)->setRepeatedWallTimeOption((UCalendarWallTimeOption) option);
	} else {
		CAL(c)->setSkippedWallTimeOption((UCalendarWallTimeOption) option);
	}
}
UEnumeration *rhp_cal_keyword_values(const char *key, const char *locale, int32_t common, UErrorCode *status) {
	StringEnumeration *se = Calendar::getKeywordValuesForLocale(key, Locale::createFromName(locale), (UBool) common, *status);
	if (se == NULL) {
		return NULL;
	}
	UErrorCode st = U_ZERO_ERROR;
	return uenum_openFromStringEnumeration(se, &st);
}
int32_t rhp_cal_available_count(void) {
	int32_t count = 0;
	Calendar::getAvailableLocales(count);
	return count;
}
const char *rhp_cal_available_locale(int32_t i) {
	int32_t count = 0;
	const Locale *l = Calendar::getAvailableLocales(count);
	return l[i].getName();
}
void rhp_gcal_set_change(void *c, double date, UErrorCode *status) {
	((GregorianCalendar *) c)->setGregorianChange((UDate) date, *status);
}
double rhp_gcal_get_change(const void *c) { return ((const GregorianCalendar *) c)->getGregorianChange(); }
int32_t rhp_gcal_is_leap(const void *c, int32_t y) { return ((const GregorianCalendar *) c)->isLeapYear(y); }

/* --- DateFormat (dateformat/) ---------------------------------------- */

/* The locale `datefmt_ctor` checks: -1 bogus, else the length of its ISO3
 * language. */
int32_t rhp_locale_iso3_len(const char *name) {
	Locale l = Locale::createFromName(name);
	if (l.isBogus()) {
		return -1;
	}
	return (int32_t) strlen(l.getISO3Language());
}
/* `datefmt_process_calendar_arg`'s calendars: 0 gregorian, 1 the locale's,
 * 2 the proleptic gregorian one (its Julian cutover at -infinity). */
void *rhp_datefmt_new_calendar(int32_t kind, const char *locale, UErrorCode *status) {
	Locale l = Locale::createFromName(locale);
	if (kind == 1) {
		return Calendar::createInstance(l, *status);
	}
	GregorianCalendar *gcal = new GregorianCalendar(l, *status);
	if (kind == 2) {
		gcal->setGregorianChange(-std::numeric_limits<double>::infinity(), *status);
	}
	return gcal;
}
void rhp_datefmt_adopt_calendar(void *df, void *cal) { ((DateFormat *) df)->adoptCalendar((Calendar *) cal); }
void rhp_datefmt_set_calendar(void *df, const void *cal) { ((DateFormat *) df)->setCalendar(*(const Calendar *) cal); }
void rhp_datefmt_adopt_tz(void *df, void *tz) { ((DateFormat *) df)->adoptTimeZone((TimeZone *) tz); }
const void *rhp_datefmt_get_tz(const void *df) { return &((const DateFormat *) df)->getTimeZone(); }
const void *rhp_datefmt_get_calendar(const void *df) { return ((const DateFormat *) df)->getCalendar(); }

/* `datefmt_format_object`'s formatting: `cal` and `tz` adopted; a pattern
 * (UTF-8, NULL for none) or the two styles. */
UChar *rhp_datefmt_format_object(void *cal, void *tz, double date, const char *pattern,
		int32_t date_style, int32_t time_style, const char *locale, int32_t *len, int32_t *which, UErrorCode *status) {
	std::unique_ptr<Calendar> c((Calendar *) cal);
	std::unique_ptr<TimeZone> z((TimeZone *) tz);
	std::unique_ptr<DateFormat> df;
	*which = 0;
	if (pattern) {
		df.reset(new icu::SimpleDateFormat(UnicodeString::fromUTF8(icu::StringPiece(pattern)),
			Locale::createFromName(locale), *status));
		if (U_FAILURE(*status)) {
			*which = 1;
			return NULL;
		}
	} else {
		df.reset(DateFormat::createDateTimeInstance((DateFormat::EStyle) date_style,
			(DateFormat::EStyle) time_style, Locale::createFromName(locale)));
		if (!df) {
			*which = 2;
			return NULL;
		}
	}
	df->adoptCalendar(c.release());
	df->adoptTimeZone(z.release());
	UnicodeString result;
	df->format((UDate) date, result);
	return copy_ustr(result, len);
}

/* --- NumberFormat (formatter/) --------------------------------------- */

/* `numfmt_ctor`'s formatter for a style; as in php it can be both there
 * and failed. A NumberFormat is what ICU's unum functions work on. */
UNumberFormat *rhp_numfmt_create(int64_t style, const UChar *pattern, int32_t pattern_len,
		const char *locale, UErrorCode *status) {
	Locale loc(locale);
	UnicodeString upattern(pattern, pattern_len);
	NumberFormat *nf = NULL;
	switch (style) {
		case UNUM_PATTERN_DECIMAL: {
			icu::DecimalFormatSymbols *syms = new icu::DecimalFormatSymbols(loc, *status);
			if (U_FAILURE(*status)) {
				delete syms;
				break;
			}
			nf = new icu::DecimalFormat(upattern, syms, *status);
			break;
		}
		case UNUM_PATTERN_RULEBASED: {
			UParseError parse_error;
			nf = new RuleBasedNumberFormat(upattern, loc, parse_error, *status);
			break;
		}
		case UNUM_SPELLOUT:
			nf = new RuleBasedNumberFormat(icu::URBNF_SPELLOUT, loc, *status);
			break;
		case UNUM_ORDINAL:
			nf = new RuleBasedNumberFormat(icu::URBNF_ORDINAL, loc, *status);
			break;
		case UNUM_DURATION:
			nf = new RuleBasedNumberFormat(icu::URBNF_DURATION, loc, *status);
			break;
		case UNUM_NUMBERING_SYSTEM: {
			UErrorCode local = U_ZERO_ERROR;
			if (loc.getKeywordValue("numbers", NULL, 0, local) > 0) {
				nf = NumberFormat::createInstance(loc, UNUM_DEFAULT, *status);
			} else {
				nf = new RuleBasedNumberFormat(icu::URBNF_NUMBERING_SYSTEM, loc, *status);
			}
			break;
		}
		case UNUM_DECIMAL_COMPACT_SHORT:
			nf = icu::CompactDecimalFormat::createInstance(loc, UNUM_SHORT, *status);
			break;
		case UNUM_DECIMAL_COMPACT_LONG:
			nf = icu::CompactDecimalFormat::createInstance(loc, UNUM_LONG, *status);
			break;
		default:
			nf = NumberFormat::createInstance(loc, static_cast<UNumberFormatStyle>(style), *status);
			break;
	}
	return (UNumberFormat *) nf;
}

/* `numfmt_parse`'s parsing, from `*pos`: `*i` for an integer type, `*d` for
 * a double. A failure to parse keeps the position. */
void rhp_numfmt_parse(const UNumberFormat *nf, const UChar *text, int32_t len, int32_t *pos,
		int32_t type, int64_t *i, double *d, UErrorCode *status) {
	Formattable result;
	icu::ParsePosition pp(*pos);
	((const NumberFormat *) nf)->parse(UnicodeString(text, len), result, pp);
	if (pp.getErrorIndex() >= 0) {
		*status = U_PARSE_ERROR;
		return;
	}
	*pos = pp.getIndex();
	switch (type) {
		case 1: *i = result.getLong(*status); break;
		case 2: *i = result.getInt64(*status); break;
		default: *d = result.getDouble(*status); break;
	}
}

/* `numfmt_format_currency`'s formatting; NULL after a failure. */
UChar *rhp_numfmt_format_currency(const UNumberFormat *nf, double number, const UChar *currency,
		int32_t *len, UErrorCode *status) {
	icu::CurrencyAmount *amount = new icu::CurrencyAmount(number, currency, *status);
	if (U_FAILURE(*status)) {
		delete amount;
		return NULL;
	}
	Formattable fmt;
	fmt.adoptObject(amount);
	UnicodeString result;
	icu::FieldPosition pos;
	((const NumberFormat *) nf)->format(fmt, result, pos, *status);
	return U_FAILURE(*status) ? NULL : copy_ustr(result, len);
}

/* `numfmt_parse_currency`'s parsing, from `*pos`. ICU's
 * unum_parseDoubleCurrency reads the amount without looking whether there
 * is one (a position at the end of the text gives none and no error). */
double rhp_numfmt_parse_currency(const UNumberFormat *nf, const UChar *text, int32_t len, int32_t *pos,
		UChar currency[4], UErrorCode *status) {
	icu::ParsePosition pp(*pos);
	std::unique_ptr<icu::CurrencyAmount> amount(
		((const NumberFormat *) nf)->parseCurrency(UnicodeString(text, len), pp));
	if (!amount || pp.getErrorIndex() >= 0) {
		*status = U_PARSE_ERROR;
		return 0;
	}
	*pos = pp.getIndex();
	u_strncpy(currency, amount->getISOCurrency(), 4);
	return amount->getNumber().getDouble(*status);
}

/* --- IntlNumberRangeFormatter (rangeformatter/) ----------------------- */

struct rhp_range_number {
	int32_t is_double;
	double d;
	int64_t i;
};

/* NULL when the skeleton is bad (the status says how). */
void *rhp_rangefmt_create(const char *skeleton, int32_t skeleton_len, const char *locale,
		int32_t collapse, int32_t identity_fallback, UErrorCode *status) {
	UnicodeString skeleton_ustr(skeleton, skeleton_len);
	icu::number::UnlocalizedNumberFormatter nf =
		icu::number::NumberFormatter::forSkeleton(skeleton_ustr, *status);
	if (U_FAILURE(*status)) {
		return NULL;
	}
	return new LocalizedNumberRangeFormatter(
		icu::number::NumberRangeFormatter::with()
			.locale(locale)
			.numberFormatterBoth(nf)
			.collapse(static_cast<UNumberRangeCollapse>(collapse))
			.identityFallback(static_cast<UNumberRangeIdentityFallback>(identity_fallback)));
}
void rhp_rangefmt_delete(void *f) { delete (LocalizedNumberRangeFormatter *) f; }
static Formattable range_number(const rhp_range_number *n) {
	Formattable f;
	if (n->is_double) {
		f.setDouble(n->d);
	} else {
		f.setInt64(n->i);
	}
	return f;
}
UChar *rhp_rangefmt_format(const void *f, const rhp_range_number *start, const rhp_range_number *end,
		int32_t *len, UErrorCode *status) {
	UnicodeString result = ((const LocalizedNumberRangeFormatter *) f)
		->formatFormattableRange(range_number(start), range_number(end), *status)
		.toString(*status);
	return U_FAILURE(*status) ? NULL : copy_ustr(result, len);
}

/* --- Spoofchecker (spoofchecker/) ------------------------------------- */

/* uspoof's functions for bidirectional text, which came with ICU 74 (php
 * leaves the methods out with an older one). */
int32_t rhp_spoof_bidi_skeleton(const USpoofChecker *c, int32_t direction, const char *id, int32_t len,
		char *dest, int32_t cap, UErrorCode *status) {
#if U_ICU_VERSION_MAJOR_NUM >= 74
	return uspoof_getBidiSkeletonUTF8(c, (UBiDiDirection) direction, id, len, dest, cap, status);
#else
	*status = U_UNSUPPORTED_ERROR;
	return 0;
#endif
}
int32_t rhp_spoof_bidi_confusable(const USpoofChecker *c, int32_t direction, const char *id1, int32_t len1,
		const char *id2, int32_t len2, UErrorCode *status) {
#if U_ICU_VERSION_MAJOR_NUM >= 74
	return uspoof_areBidiConfusableUTF8(c, (UBiDiDirection) direction, id1, len1, id2, len2, status);
#else
	*status = U_UNSUPPORTED_ERROR;
	return 0;
#endif
}

/* --- IntlChar (uchar/) ------------------------------------------------ */

/* `convert_cp`'s U8_NEXT from index 0; the index after. */
int32_t rhp_u8_next(const uint8_t *s, int32_t len, UChar32 *cp) {
	int32_t i = 0;
	UChar32 c;
	U8_NEXT(s, i, len, c);
	*cp = c;
	return i;
}
/* U8_NEXT from index `i` (UConverter's toUCallback strings); the index after. */
int32_t rhp_u8_next_from(const uint8_t *s, int32_t i, int32_t len, UChar32 *cp) {
	UChar32 c;
	U8_NEXT(s, i, len, c);
	*cp = c;
	return i;
}

} /* extern "C" */
