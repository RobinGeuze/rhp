//! ext/libxml/image_svg.c: the SVG handler of getimagesize() and
//! exif_imagetype().

use std::ffi::{c_char, c_int, c_void};
use std::ptr;

use super::sys;
use crate::ext::standard::image::{GfxInfo, ImageHandler, Stream};

const READER_TYPE_ELEMENT: c_int = 1;
/// XML_PARSE_NOERROR | XML_PARSE_NOWARNING | XML_PARSE_NONET
const OPTIONS: c_int = 1 << 5 | 1 << 6 | 1 << 11;

/// php_libxml_svg_stream_read.
unsafe extern "C" fn stream_read(ctx: *mut c_void, buf: *mut c_char, len: c_int) -> c_int {
    // SAFETY: `ctx` is the Stream that image_handle() lends to the reader,
    // and libxml2 gives room for `len` bytes.
    unsafe {
        let got = (*ctx.cast::<Stream>()).read(len.max(0) as usize);
        ptr::copy_nonoverlapping(got.as_ptr(), buf.cast::<u8>(), got.len());
        got.len() as c_int
    }
}

/// php_libxml_parse_dimension: digits and an optional unit of letters,
/// `[0-9]+[a-zA-Z]*`, as the number and the unit.
fn parse_dimension(input: &[u8]) -> Option<(&[u8], &[u8])> {
    let digits = input.iter().take_while(|c| c.is_ascii_digit()).count();
    let (number, unit) = input.split_at(digits);
    (digits > 0 && unit.iter().all(u8::is_ascii_alphabetic)).then_some((number, unit))
}

/// ZEND_STRTOL (which stops at ZEND_LONG_MAX) into an unsigned int.
fn to_uint(digits: &[u8]) -> u32 {
    digits.iter().fold(0i64, |n, c| {
        n.saturating_mul(10).saturating_add(i64::from(c - b'0'))
    }) as u32
}

/// php_libxml_svg_image_handle.
fn image_handle(s: &mut Stream) -> Option<GfxInfo> {
    if !s.rewind() {
        return None;
    }
    // Early check before doing more expensive work
    if s.getc() != i32::from(b'<') || !s.rewind() {
        return None;
    }
    // SAFETY: the reader is freed before `s` goes away, and nothing else
    // uses `s` meanwhile; the strings it returns are NUL terminated.
    unsafe {
        let mut saved = [0 as c_int; 6];
        sys::rhp_xml_sanitize_globals(saved.as_mut_ptr());
        let reader = sys::xmlReaderForIO(
            Some(stream_read),
            None,
            ptr::from_mut(s).cast(),
            ptr::null(),
            ptr::null(),
            OPTIONS,
        );
        sys::rhp_xml_restore_globals(saved.as_ptr());
        if reader.is_null() {
            return None;
        }
        let mut result = None;
        while sys::xmlTextReaderRead(reader) == 1 {
            if sys::xmlTextReaderNodeType(reader) == READER_TYPE_ELEMENT {
                // Root must be an svg element
                let name = sys::xmlTextReaderConstLocalName(reader);
                if !name.is_null() && bytes(name).eq_ignore_ascii_case(b"svg") {
                    result = dimensions(reader);
                }
                break;
            }
        }
        sys::xmlFreeTextReader(reader);
        result
    }
}

unsafe fn bytes<'a>(p: *const sys::xmlChar) -> &'a [u8] {
    unsafe { std::ffi::CStr::from_ptr(p.cast()).to_bytes() }
}

unsafe fn dimensions(reader: *mut sys::xmlTextReader) -> Option<GfxInfo> {
    let attribute = |name: &std::ffi::CStr| unsafe {
        let p = sys::xmlTextReaderGetAttribute(reader, name.as_ptr().cast());
        (!p.is_null()).then(|| {
            let v = bytes(p).to_vec();
            sys::xml_free(p);
            v
        })
    };
    let (width, height) = (attribute(c"width")?, attribute(c"height")?);
    let (width, width_unit) = parse_dimension(&width)?;
    let (height, height_unit) = parse_dimension(&height)?;
    let unit = |u: &[u8]| (!u.is_empty()).then(|| u.to_vec());
    Some(GfxInfo {
        width: to_uint(width),
        height: to_uint(height),
        width_unit: unit(width_unit),
        height_unit: unit(height_unit),
        ..Default::default()
    })
}

pub(crate) static SVG_IMAGE_HANDLER: ImageHandler = ImageHandler {
    mime_type: "image/svg+xml",
    extension: ".svg",
    identify: |s| image_handle(s).is_some(),
    get_info: image_handle,
};
