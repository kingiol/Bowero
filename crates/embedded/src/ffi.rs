use crate::Embedded;
use bowero_runtime::{Error, Result};
use serde_json::{Value, json};
use std::{
    ffi::{CStr, CString, c_char},
    path::Path,
    ptr,
};

#[unsafe(no_mangle)]
unsafe extern "C" fn bowero_embedded_open(
    config: *const c_char,
    state_dir: *const c_char,
    records_sink: *const c_char,
    handle: *mut *mut Embedded,
) -> *mut c_char {
    response(|| {
        if handle.is_null() {
            return Err(Error::new(
                "invalid_input",
                "A runtime output handle is required",
            ));
        }
        let config = unsafe { text(config) }?;
        let state_dir = unsafe { text(state_dir) }?;
        let records_sink = unsafe { optional_text(records_sink) }?;
        let runtime = Embedded::open(Path::new(config), Path::new(state_dir), records_sink)?;
        unsafe { handle.write(Box::into_raw(Box::new(runtime))) };
        Ok(Value::Null)
    })
}

#[unsafe(no_mangle)]
unsafe extern "C" fn bowero_embedded_call(
    handle: *mut Embedded,
    operation: *const c_char,
    once: bool,
    cursor: *const c_char,
    limit: usize,
) -> *mut c_char {
    response(|| {
        let runtime = unsafe { handle.as_ref() }
            .ok_or_else(|| Error::new("runtime_closed", "The embedded runtime is closed"))?;
        match unsafe { text(operation) }? {
            "start" => runtime.start(once).map(|()| Value::Null),
            "stop" => runtime.stop().map(|()| Value::Null),
            "status" => runtime.status().map(|status| json!(status)),
            "records" => runtime
                .records(unsafe { optional_text(cursor) }?, limit)
                .map(|page| json!(page)),
            _ => Err(Error::new(
                "invalid_operation",
                "Unknown embedded operation",
            )),
        }
    })
}

#[unsafe(no_mangle)]
unsafe extern "C" fn bowero_embedded_close(handle: *mut Embedded) -> *mut c_char {
    response(|| {
        if !handle.is_null() {
            unsafe { Box::from_raw(handle) }.close()?;
        }
        Ok(Value::Null)
    })
}

#[unsafe(no_mangle)]
unsafe extern "C" fn bowero_embedded_free(text: *mut c_char) {
    if !text.is_null() {
        drop(unsafe { CString::from_raw(text) });
    }
}

unsafe fn text<'a>(value: *const c_char) -> Result<&'a str> {
    unsafe { optional_text(value) }?
        .ok_or_else(|| Error::new("invalid_input", "A string is required"))
}

unsafe fn optional_text<'a>(value: *const c_char) -> Result<Option<&'a str>> {
    if value.is_null() {
        return Ok(None);
    }
    unsafe { CStr::from_ptr(value) }
        .to_str()
        .map(Some)
        .map_err(|_| Error::new("invalid_input", "Expected a UTF-8 string"))
}

fn response(operation: impl FnOnce() -> Result<Value> + std::panic::UnwindSafe) -> *mut c_char {
    let value = match std::panic::catch_unwind(operation) {
        Ok(Ok(value)) => json!({ "value": value }),
        Ok(Err(error)) => json!({ "error": { "code": error.code, "message": error.message } }),
        Err(_) => {
            json!({ "error": { "code": "runtime_panic", "message": "The embedded runtime failed" } })
        }
    };
    CString::new(value.to_string()).map_or(ptr::null_mut(), CString::into_raw)
}
