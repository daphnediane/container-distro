/*
 * Copyright (c) 2026 Daphne Pfister
 * SPDX-License-Identifier: BSD-2-Clause
 * See LICENSE file for full license text
 */

//! Minimal audited libxpc FFI for the Apple container API server.

use std::ffi::{CStr, CString, c_char, c_int, c_void};

use anyhow::{Context, Result, bail};
use block2::RcBlock;
use serde::Serialize;

pub(crate) const APISERVER_SERVICE: &str = "com.apple.container.apiserver";

/// Code requirement the apiserver must satisfy: Apple's signed release
/// build, by identifier and team. This mirrors container-mount's XPC pin.
pub(crate) const APISERVER_REQUIREMENT: &str = "identifier \"com.apple.container.apiserver\" \
     and anchor apple generic and certificate leaf[subject.OU] = \"UPBK2H6LZM\"";

pub(crate) type XpcObject = *mut c_void;

#[repr(C)]
struct Opaque {
    _private: [u8; 0],
}

unsafe extern "C" {
    static _xpc_type_dictionary: Opaque;
    static _xpc_type_error: Opaque;
    static _xpc_error_key_description: *const c_char;

    fn xpc_connection_create_mach_service(
        name: *const c_char,
        queue: *mut c_void,
        flags: u64,
    ) -> XpcObject;
    fn xpc_connection_set_event_handler(connection: XpcObject, handler: *const c_void);
    fn xpc_connection_set_peer_code_signing_requirement(
        connection: XpcObject,
        requirement: *const c_char,
    ) -> c_int;
    fn xpc_connection_activate(connection: XpcObject);
    fn xpc_connection_cancel(connection: XpcObject);
    fn xpc_connection_send_message_with_reply_sync(
        connection: XpcObject,
        message: XpcObject,
    ) -> XpcObject;

    fn xpc_dictionary_create_empty() -> XpcObject;
    fn xpc_dictionary_set_string(dictionary: XpcObject, key: *const c_char, value: *const c_char);
    fn xpc_dictionary_set_data(
        dictionary: XpcObject,
        key: *const c_char,
        bytes: *const c_void,
        length: usize,
    );
    fn xpc_dictionary_set_bool(dictionary: XpcObject, key: *const c_char, value: bool);
    fn xpc_dictionary_set_fd(dictionary: XpcObject, key: *const c_char, fd: c_int);
    fn xpc_dictionary_get_string(dictionary: XpcObject, key: *const c_char) -> *const c_char;
    fn xpc_dictionary_get_data(
        dictionary: XpcObject,
        key: *const c_char,
        length: *mut usize,
    ) -> *const c_void;
    fn xpc_dictionary_get_int64(dictionary: XpcObject, key: *const c_char) -> i64;
    fn xpc_get_type(object: XpcObject) -> *const Opaque;
    fn xpc_release(object: XpcObject);
}

/// An owned XPC object reference.
pub(crate) struct Object(XpcObject);

impl Object {
    fn new(raw: XpcObject) -> Result<Self> {
        if raw.is_null() {
            bail!("libxpc returned a null object");
        }
        Ok(Self(raw))
    }

    pub(crate) fn dictionary() -> Result<Self> {
        // SAFETY: the returned object is owned and released by `Object`.
        unsafe { Self::new(xpc_dictionary_create_empty()) }
    }

    pub(crate) fn as_ptr(&self) -> XpcObject {
        self.0
    }
}

impl Drop for Object {
    fn drop(&mut self) {
        // SAFETY: `Object` owns this reference exactly once.
        unsafe { xpc_release(self.0) };
    }
}

/// An activated client connection, canceled before release.
pub(crate) struct Connection {
    object: Object,
}

impl Connection {
    /// Connect to the release-signed Apple container API server.
    pub(crate) fn apiserver() -> Result<Self> {
        let service = CString::new(APISERVER_SERVICE)?;
        let requirement = CString::new(APISERVER_REQUIREMENT)?;
        // SAFETY: both strings are NUL-terminated and live for the calls;
        // the returned connection is owned by `Connection`.
        unsafe {
            let raw = xpc_connection_create_mach_service(service.as_ptr(), std::ptr::null_mut(), 0);
            let object = Object::new(raw)
                .context("couldn't create an XPC connection to the container API server")?;
            let ignore = RcBlock::new(|_event: XpcObject| {});
            xpc_connection_set_event_handler(object.as_ptr(), (&raw const *ignore).cast());
            if xpc_connection_set_peer_code_signing_requirement(
                object.as_ptr(),
                requirement.as_ptr(),
            ) != 0
            {
                bail!("couldn't pin the container API server's code signature");
            }
            xpc_connection_activate(object.as_ptr());
            Ok(Self { object })
        }
    }

    /// Send one request dictionary and return its validated reply dictionary.
    /// XPC transport errors and JSON protocol errors are both `Err`.
    pub(crate) fn request(&self, message: &Object) -> Result<Object> {
        // SAFETY: connection and message are live owned objects. The returned
        // reply is owned and type-checked before dictionary accessors are used.
        unsafe {
            let reply = Object::new(xpc_connection_send_message_with_reply_sync(
                self.object.as_ptr(),
                message.as_ptr(),
            ))?;
            let kind = xpc_get_type(reply.as_ptr());
            if kind == &raw const _xpc_type_error {
                let key = _xpc_error_key_description;
                let text = (!key.is_null())
                    .then(|| xpc_dictionary_get_string(reply.as_ptr(), key))
                    .filter(|p| !p.is_null())
                    .map(|p| CStr::from_ptr(p).to_string_lossy().into_owned())
                    .unwrap_or_else(|| "unknown XPC connection error".into());
                bail!("container API server XPC connection failed or was rejected: {text}");
            }
            if kind != &raw const _xpc_type_dictionary {
                bail!("unexpected non-dictionary reply from the container API server");
            }
            if let Some(raw) = get_data(&reply, c"com.apple.container.xpc.error") {
                bail!("container API server error: {}", error_message(&raw));
            }
            Ok(reply)
        }
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        // SAFETY: the connection is still owned here; cancel before `Object`
        // releases it, as required for activated XPC connections.
        unsafe { xpc_connection_cancel(self.object.as_ptr()) };
    }
}

pub(crate) fn set_string(message: &Object, key: &CStr, value: &str) -> Result<()> {
    let value = CString::new(value).context("XPC string value contains NUL")?;
    // SAFETY: both pointers are valid NUL-terminated strings for the call;
    // libxpc copies the string into the dictionary.
    unsafe { xpc_dictionary_set_string(message.as_ptr(), key.as_ptr(), value.as_ptr()) };
    Ok(())
}

pub(crate) fn set_data(message: &Object, key: &CStr, value: &[u8]) {
    // SAFETY: `value` is a valid byte slice for the duration of the call;
    // libxpc copies it into the dictionary.
    unsafe {
        xpc_dictionary_set_data(
            message.as_ptr(),
            key.as_ptr(),
            value.as_ptr().cast(),
            value.len(),
        )
    };
}

pub(crate) fn set_json<T: Serialize>(message: &Object, key: &CStr, value: &T) -> Result<()> {
    let data = serde_json::to_vec(value)?;
    set_data(message, key, &data);
    Ok(())
}

pub(crate) fn set_bool(message: &Object, key: &CStr, value: bool) {
    // SAFETY: message and key are valid for the call.
    unsafe { xpc_dictionary_set_bool(message.as_ptr(), key.as_ptr(), value) };
}

pub(crate) fn set_fd(message: &Object, key: &CStr, fd: c_int) {
    // SAFETY: the caller passes a valid open fd; libxpc boxes it in the
    // dictionary and the descriptor remains owned by the caller.
    unsafe { xpc_dictionary_set_fd(message.as_ptr(), key.as_ptr(), fd) };
}

pub(crate) fn get_data(object: &Object, key: &CStr) -> Option<Vec<u8>> {
    let mut length = 0usize;
    // SAFETY: object is a live dictionary. The returned bytes are copied
    // before the object can be released.
    unsafe {
        let ptr = xpc_dictionary_get_data(object.as_ptr(), key.as_ptr(), &mut length);
        (!ptr.is_null()).then(|| std::slice::from_raw_parts(ptr.cast::<u8>(), length).to_vec())
    }
}

pub(crate) fn get_int64(object: &Object, key: &CStr) -> i64 {
    // SAFETY: object is a live dictionary; a missing key returns zero.
    unsafe { xpc_dictionary_get_int64(object.as_ptr(), key.as_ptr()) }
}

/// The `message` of the apiserver's JSON error payload, or raw text when
/// malformed.
fn error_message(raw: &[u8]) -> String {
    serde_json::from_slice::<serde_json::Value>(raw)
        .ok()
        .and_then(|v| v.get("message")?.as_str().map(str::to_owned))
        .unwrap_or_else(|| String::from_utf8_lossy(raw).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn error_message_reads_json_payload() {
        let raw = br#"{"code":"notFound","message":"container x not found"}"#;
        assert_eq!(error_message(raw), "container x not found");
        assert_eq!(error_message(b"plain"), "plain");
    }
}
