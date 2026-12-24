//! Calls into Java. Everything happens on Android's main thread, inside a call that came from Java: what these give
//! lives until that call returns, and what has to stay longer is kept as an `Object`.

use std::{
    ffi::{CString, c_char, c_int},
    sync::OnceLock,
};

use jni::{
    JNIEnv, JavaVM,
    objects::{GlobalRef, JObject, JString, JValue, JValueOwned},
};

pub type Object = GlobalRef;

static VM: OnceLock<JavaVM> = OnceLock::new();

#[link(name = "log")]
unsafe extern "C" {
    fn __android_log_write(priority: c_int, tag: *const c_char, text: *const c_char) -> c_int;
}

const ERROR: c_int = 6;

/// To Android's log, which `adb logcat -s Arcus` shows.
pub fn log(text: &str) {
    let text = CString::new(text.replace('\0', " ")).unwrap_or_default();
    // SAFETY: both texts end with a zero and outlive the call.
    unsafe { __android_log_write(ERROR, c"Arcus".as_ptr(), text.as_ptr()) };
}

pub fn begin(env: &JNIEnv) {
    if let Ok(vm) = env.get_java_vm() {
        let _ = VM.set(vm);
    }
    std::panic::set_hook(Box::new(|panic| log(&panic.to_string())));
}

pub fn env() -> JNIEnv<'static> {
    VM.get().and_then(|vm| vm.get_env().ok()).expect("only called on the main thread, after `begin`")
}

/// What went wrong in Java is logged and forgotten: a view that can't do something isn't worth a crash.
fn checked<T>(env: &mut JNIEnv, name: &str, result: jni::errors::Result<T>) -> Option<T> {
    match result {
        Ok(value) => Some(value),
        Err(error) => {
            log(&format!("{name}: {error}"));
            if env.exception_check().unwrap_or(false) {
                let _ = env.exception_describe();
                let _ = env.exception_clear();
            }
            None
        }
    }
}

pub fn call(on: &JObject, name: &str, signature: &str, arguments: &[JValue]) -> Option<JValueOwned<'static>> {
    let mut env = env();
    let result = env.call_method(on, name, signature, arguments);
    checked(&mut env, name, result)
}

pub fn call_static(class: &str, name: &str, signature: &str, arguments: &[JValue]) -> Option<JValueOwned<'static>> {
    let mut env = env();
    let result = env.call_static_method(class, name, signature, arguments);
    checked(&mut env, name, result)
}

/// For a method that gives an object. None when it gives null.
pub fn get(on: &JObject, name: &str, signature: &str, arguments: &[JValue]) -> Option<JObject<'static>> {
    call(on, name, signature, arguments).and_then(|value| value.l().ok()).filter(|object| !object.is_null())
}

pub fn is(on: &JObject, name: &str) -> bool {
    call(on, name, "()Z", &[]).and_then(|value| value.z().ok()).unwrap_or(false)
}

pub fn new(class: &str, signature: &str, arguments: &[JValue]) -> JObject<'static> {
    let mut env = env();
    let result = env.new_object(class, signature, arguments);
    checked(&mut env, class, result).unwrap_or_default()
}

pub fn field(on: &JObject, name: &str, kind: &str) -> Option<JObject<'static>> {
    let mut env = env();
    let result = env.get_field(on, name, kind);
    checked(&mut env, name, result).and_then(|value| value.l().ok()).filter(|object| !object.is_null())
}

pub fn constant(class: &str, name: &str, kind: &str) -> JObject<'static> {
    let mut env = env();
    let result = env.get_static_field(class, name, kind);
    checked(&mut env, name, result).and_then(|value| value.l().ok()).unwrap_or_default()
}

pub fn keep(object: &JObject) -> Object {
    env().new_global_ref(object).expect("memory for a reference")
}

pub fn text(text: &str) -> JObject<'static> {
    env().new_string(text).map(JObject::from).unwrap_or_default()
}

pub fn ints(values: &[i32]) -> JObject<'static> {
    let env = env();
    let Ok(array) = env.new_int_array(values.len() as i32) else { return JObject::null() };
    let _ = env.set_int_array_region(&array, 0, values);
    array.into()
}

/// A text Java gave. Empty when it is null.
pub fn string(env: &mut JNIEnv, text: &JString) -> String {
    if text.is_null() { String::new() } else { env.get_string(text).map(String::from).unwrap_or_default() }
}
